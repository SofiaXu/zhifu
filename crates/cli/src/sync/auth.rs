//! Credentials stay outside the Git tree. No passwords or tokens in argv.

use super::{Api, state_path};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    StatusCode, Url,
    blocking::{Client, RequestBuilder},
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{fs, io, path::PathBuf, thread, time::Duration};
use zhifu_core::{Vault, atomic, sha, valid_id};

#[derive(Debug)]
pub(crate) struct AccessDenied;

impl std::fmt::Display for AccessDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("会话已失效或权限不足，请重新登录")
    }
}
impl std::error::Error for AccessDenied {}

/// Share the authenticated HTTP client and opaque binding digests, never the credential.
pub(crate) struct ExchangeAccess {
    pub server: String,
    pub owner: String,
    pub session: String,
    pub http: Client,
    pub compatible: bool,
}

pub(crate) fn exchange_access(v: &Vault) -> Result<Option<ExchangeAccess>> {
    if !session_path(v).try_exists()? {
        return Ok(None);
    }
    let s = read_session(v)?;
    let owner = sha(serde_json::to_vec(&(&s.server, &s.id))?);
    let session = sha(serde_json::to_vec(&(&owner, &s.token))?);
    let compatible =
        super::Progress::read(v)?.is_none_or(|p| p.server == s.server && p.owner == s.id);
    Ok(Some(ExchangeAccess {
        server: s.server,
        owner,
        session,
        http: build(Some(&s.token))?,
        compatible,
    }))
}

pub(crate) fn cache_path(v: &Vault) -> PathBuf {
    v.root.join("cache/team/team-index.dat")
}
pub(crate) fn policy_path(v: &Vault) -> PathBuf {
    v.root.join("state/exchange-v1/team-policy.json")
}
pub(crate) fn clear_team(v: &Vault, policy: bool) -> Result<()> {
    for path in [policy.then(|| policy_path(v)), Some(cache_path(v))]
        .into_iter()
        .flatten()
    {
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Session {
    server: String,
    username: String,
    id: String,
    token: String,
}

fn session_path(v: &Vault) -> PathBuf {
    state_path(v).join("session.dat")
}

#[cfg(windows)]
pub(crate) fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads src synchronously. It allocates the output on
    // success, copied and released once below. No machine-wide key is used.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &src,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error()).context("Windows 登录凭据不可用");
        }
        if out.pbData.is_null() {
            bail!("Windows 登录凭据为空");
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}

// atomic() creates the file with mode 0600. The vault root has mode 0700.
#[cfg(unix)]
pub(crate) fn protect(input: &[u8], _: bool) -> Result<Vec<u8>> {
    Ok(input.to_vec())
}

fn read_session(v: &Vault) -> Result<Session> {
    let p = session_path(v);
    let metadata = fs::symlink_metadata(&p).context("请先运行 zhifu sync login")?;
    ensure!(
        metadata.is_file() && metadata.len() < 65536,
        "登录凭据文件无效"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "登录凭据只允许当前用户读取"
        );
    }
    let session: Session = serde_json::from_slice(&protect(&fs::read(p)?, false)?)?;
    ensure!(
        base(&session.server)? == session.server && valid_id(&session.id),
        "登录凭据无效"
    );
    Ok(session)
}

pub(super) fn base(input: &str) -> Result<String> {
    let url = Url::parse(input).context("请使用完整的服务器网址")?;
    ensure!(
        url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "服务器网址不能包含凭据、查询或片段"
    );
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && loopback),
        "服务器必须使用 HTTPS，本机回环地址除外"
    );
    let mut root = url.as_str().trim_end_matches('/').to_owned();
    if !root.ends_with("/api/v1") {
        root.push_str("/api/v1");
    }
    Ok(root)
}

fn build(token: Option<&str>) -> Result<Client> {
    let mut headers = HeaderMap::new();
    if let Some(token) = token {
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);
    }
    Ok(Client::builder()
        .default_headers(headers)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(90))
        .build()?)
}

pub(super) fn connect(v: &Vault) -> Result<Api> {
    let session = read_session(v)?;
    Ok(Api {
        http: build(Some(&session.token))?,
        server: session.server,
        id: session.id,
    })
}

#[derive(Deserialize)]
struct Login {
    token: String,
    user: User,
}

#[derive(Deserialize)]
struct User {
    id: String,
    username: String,
}

pub(super) fn login(v: &Vault, server: &str, username: &str, stdin: bool) -> Result<Value> {
    let server = base(server)?;
    let password = if stdin {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        line.trim_end_matches(['\n', '\r']).to_owned()
    } else {
        rpassword::prompt_password("知府密码：")?
    };
    ensure!(!password.is_empty(), "密码不能为空");
    let response = build(None)?
        .post(format!("{server}/auth/login"))
        .json(&json!({"username":username,"password":password}))
        .send()?;
    ensure!(
        response.status().is_success(),
        "登录失败，HTTP {}",
        response.status()
    );
    let login: Login = response.json()?;
    ensure!(
        valid_id(&login.user.id) && !login.token.is_empty(),
        "登录响应无效"
    );
    let session = Session {
        server,
        username: login.user.username,
        id: login.user.id,
        token: login.token,
    };
    let old = connect(v).ok();
    clear_team(v, true)?;
    atomic(
        &session_path(v),
        protect(&serde_json::to_vec(&session)?, true)?,
    )?;
    if let Some(old) = old {
        // Best effort only. A previous server may no longer be available.
        let _ = old
            .http
            .post(format!("{}/auth/logout", old.server))
            .timeout(Duration::from_secs(4))
            .send();
    }
    Ok(json!({"server":session.server,"username":session.username,"logged_in":true}))
}

pub(super) fn logout(v: &Vault) -> Result<Value> {
    let revoked = connect(v).is_ok_and(|api| {
        api.http
            .post(format!("{}/auth/logout", api.server))
            .send()
            .is_ok_and(|r| r.status().is_success() || r.status() == StatusCode::UNAUTHORIZED)
    });
    if session_path(v).try_exists()? {
        fs::remove_file(session_path(v))?;
    }
    clear_team(v, true)?;
    Ok(json!({"logged_in":false,"remote_revoked":revoked}))
}

pub(super) fn info(v: &Vault) -> Result<Value> {
    if !session_path(v).try_exists()? {
        return Ok(json!({"logged_in":false}));
    }
    let s = read_session(v)?;
    Ok(json!({"logged_in":true,"username":s.username,"server":s.server}))
}

// Used only for idempotent requests. Read the complete body before deciding
// success: a dropped connection mid-chunk should retry the same offset.
pub(super) fn fetch(request: RequestBuilder) -> Result<(StatusCode, Vec<u8>)> {
    for attempt in 0..4 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(150 << (attempt - 1)));
        }
        let result = request
            .try_clone()
            .context("请求不可重试")?
            .send()
            .and_then(|r| {
                let status = r.status();
                // Enforce revocation on headers, even if the body is truncated.
                if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                    return Ok((status, Vec::new()));
                }
                Ok((status, r.bytes()?.to_vec()))
            });
        match result {
            Ok((StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, _)) => {
                return Err(AccessDenied.into());
            }
            Ok((status, _))
                if attempt < 3 && matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504) =>
            {
                continue;
            }
            Ok(reply) => return Ok(reply),
            Err(e) if attempt < 3 && !e.is_builder() => continue,
            Err(e) => return Err(e.without_url()).context("同步网络请求失败，可稍后重试"),
        }
    }
    unreachable!()
}

pub(super) fn response<T: DeserializeOwned>(status: StatusCode, body: &[u8]) -> Result<T> {
    match status.as_u16() {
        200..=299 => Ok(serde_json::from_slice(body)?),
        401 => bail!("登录已失效，请重新登录"),
        403 => bail!("账号无权访问私人库"),
        409 => bail!("版本或续传位置冲突，请重新同步。云端若已回退，请先恢复到独立目录核对"),
        413 => bail!("请求超过服务器允许的大小"),
        507 => bail!("私人空间配额不足，请联系管理员"),
        _ => bail!("私人同步失败，HTTP {status}"),
    }
}

pub(crate) fn get_json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let (status, body) = fetch(request)?;
    response(status, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_server_origin() {
        assert_eq!(
            base("https://example.org/api/v1/").unwrap(),
            "https://example.org/api/v1"
        );
        assert_eq!(
            base("http://[::1]:8080").unwrap(),
            "http://[::1]:8080/api/v1"
        );
        for url in [
            "http://example.org",
            "http://localhost.example.org",
            "https://abc@example.org",
            "https://example.org/?api_key=a",
            "file:///tmp",
        ] {
            assert!(base(url).is_err());
        }
    }

    #[test]
    fn stored_session_permissions_and_round_trip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let v = Vault::init(tmp.path().into())?;
        let s = Session {
            server: base("https://example.org")?,
            username: "tester".into(),
            id: uuid::Uuid::new_v4().to_string(),
            token: "only-test-token".into(),
        };
        atomic(&session_path(&v), protect(&serde_json::to_vec(&s)?, true)?)?;
        assert_eq!(read_session(&v)?.token, s.token);
        assert!(!info(&v)?.to_string().contains(&s.token));
        #[cfg(windows)]
        assert!(!String::from_utf8_lossy(&fs::read(session_path(&v))?).contains(&s.token));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(session_path(&v), fs::Permissions::from_mode(0o644))?;
            assert!(read_session(&v).is_err());
        }
        Ok(())
    }
}
