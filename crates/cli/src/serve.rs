//! Local-only UI. The URL fragment is never part of an HTTP request. The
//! server has no file browser, shell, network proxy or generic CLI endpoint.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{Read, Write},
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, ResponseBox, Server};
use uuid::Uuid;
use zhifu_core::Vault;

mod actions;
use actions::Action;

#[derive(clap::Args)]
pub struct ServeArgs {
    /// Local IPv4 port. The default asks the OS to assign a free port.
    #[arg(long, default_value_t = 0)]
    port: u16,
}

const MAX_BODY: usize = 64 * 1024;
const IDLE: Duration = Duration::from_secs(2 * 60 * 60);
const JSON: &str = "application/json; charset=utf-8";
type Assets = HashMap<String, (&'static str, Vec<u8>)>;

fn web_directory(exe: &Path) -> Result<PathBuf> {
    let dir = exe.parent().context("找不到程序目录")?;
    let mut dirs = vec![dir.join("zhifu-web"), dir.join("web/dist")];
    if let Some(parent) = dir.parent() {
        dirs.push(parent.join("web/dist"));
        if parent.ends_with("target")
            && let Some(root) = parent.parent()
        {
            dirs.push(root.join("web/dist"));
        }
    }
    dirs.into_iter()
        .find(|base| base.join("index.html").is_file())
        .context("找不到本地工作台。请安装配套网页或在源码 web 目录运行 pnpm install --frozen-lockfile 和 pnpm run build")
}

// Preload only the distribution, never resolve a path supplied by a request.
fn load_assets(dir: &Path) -> Result<Assets> {
    let mut result = HashMap::new();
    for name in ["index.html", "seal.svg"] {
        ensure!(
            fs::symlink_metadata(dir.join(name))?.is_file(),
            "网页资源不可重定向"
        );
    }
    let page = fs::read_to_string(dir.join("index.html"))?;
    ensure!(page.contains("<head>"), "网页资源格式不正确");
    let page = page.replacen(
        "<head>",
        "<head><meta name=\"zhifu-mode\" content=\"local\">",
        1,
    );
    result.insert(
        "/".to_owned(),
        ("text/html; charset=utf-8", page.into_bytes()),
    );
    result.insert(
        "/seal.svg".into(),
        ("image/svg+xml", fs::read(dir.join("seal.svg"))?),
    );
    let assets = dir.join("assets");
    ensure!(
        assets.canonicalize()? == dir.canonicalize()?.join("assets"),
        "网页资源目录不可重定向"
    );
    for file in fs::read_dir(assets)? {
        let file = file?;
        if !file.file_type()?.is_file() {
            continue;
        }
        let path = file.path();
        let mime = match path.extension().and_then(|s| s.to_str()) {
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("woff2") => "font/woff2",
            Some("woff") => "font/woff",
            Some("ttf") => "font/ttf",
            _ => continue,
        };
        result.insert(
            format!("/assets/{}", file.file_name().to_string_lossy()),
            (mime, fs::read(path)?),
        );
    }
    Ok(result)
}

fn header(key: &str, value: &str) -> Header {
    Header::from_bytes(key, value).expect("static ASCII response header")
}

fn reply(req: Request, mut res: ResponseBox, mime: &str) {
    for (name, value) in [
        ("Content-Type", mime),
        ("X-Content-Type-Options", "nosniff"),
        ("Cache-Control", "no-store"),
        ("Referrer-Policy", "no-referrer"),
        ("Cross-Origin-Resource-Policy", "same-origin"),
        ("X-Frame-Options", "DENY"),
        (
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'none'",
        ),
    ] {
        res.add_header(header(name, value));
    }
    // Some Windows loopback transports reset a short-lived connection when
    // the last socket handle closes immediately after flushing the response.
    // Allow the peer to read it. Browser keep-alive requests take the normal path.
    #[cfg(windows)]
    if request_header(&req, "Connection").is_some_and(|value| value.eq_ignore_ascii_case("close")) {
        let version = req.http_version().clone();
        let headers = req.headers().to_vec();
        let head = req.method() == &Method::Head;
        let mut writer = req.into_writer();
        if res
            .raw_print(&mut writer, version, &headers, head, None)
            .is_ok()
            && writer.flush().is_ok()
        {
            thread::sleep(Duration::from_millis(200));
        }
        return;
    }
    let _ = req.respond(res);
}

fn error(req: Request, status: u16, text: &str) {
    reply(
        req,
        Response::from_data(json!({"error":text}).to_string())
            .with_status_code(status)
            .boxed(),
        JSON,
    )
}

fn request_header<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    let mut matches = req.headers().iter().filter(|h| h.field.equiv(name));
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first.value.as_str())
}

fn dispatch(req: Request, action: Action, root: &Path, exe: &Path) {
    let message = action.failure();
    match action.execute(root, exe) {
        Ok((res, mime)) => reply(req, res, mime),
        // CLI failures may contain paths, content or upstream diagnostics. Do
        // not return or log them, even for an authenticated local user.
        Err(_) => error(req, 422, message),
    }
}

pub fn run(root: PathBuf, args: ServeArgs) -> Result<Value> {
    drop(Vault::open(root.clone())?);
    let exe = env::current_exe()?;
    let assets = load_assets(&web_directory(&exe)?)?;
    let server = Server::http((Ipv4Addr::LOCALHOST, args.port))
        .map_err(|_| anyhow::anyhow!("无法绑定本机端口"))?;
    let port = server
        .server_addr()
        .to_ip()
        .context("本机端口不可用")?
        .port();
    let host = if port == 80 {
        "127.0.0.1".into()
    } else {
        format!("127.0.0.1:{port}")
    };
    let origin = format!("http://{host}");
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let bearer = format!("Bearer {secret}");
    println!(
        "{}",
        json!({"url":format!("{origin}/#/local?token={secret}"),"port":port,"idle_minutes":120})
    );
    std::io::stdout().flush()?;

    let (send, receive) = mpsc::sync_channel::<(Request, Action)>(8);
    let receive = Mutex::new(receive);
    thread::scope(|scope| -> Result<()> {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let job = receive.lock().expect("worker queue").recv();
                    let Ok((req, action)) = job else { break };
                    dispatch(req, action, &root, &exe);
                }
            });
        }
        // The sender must drop before joining workers, including on I/O error.
        let send = send;
        while let Some(mut req) = server.recv_timeout(IDLE)? {
            if !req.remote_addr().is_some_and(|a| a.ip().is_loopback())
                || request_header(&req, "Host") != Some(host.as_str())
                || req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Origin") && h.value.as_str() != origin)
            {
                error(req, 403, "仅允许本机同源访问");
                continue;
            }
            if req.method() == &Method::Get {
                if let Some((mime, data)) = assets.get(req.url()) {
                    reply(req, Response::from_data(data.clone()).boxed(), mime);
                } else {
                    error(req, 404, "页面不存在");
                }
                continue;
            }
            if req.method() != &Method::Post || req.url() != "/local/v1" {
                error(req, 404, "接口不存在");
                continue;
            }
            if request_header(&req, "Origin") != Some(origin.as_str())
                || req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Sec-Fetch-Site") && h.value.as_str() != "same-origin")
            {
                error(req, 403, "仅允许本机同源访问");
                continue;
            }
            if request_header(&req, "Authorization") != Some(bearer.as_str()) {
                error(req, 401, "本地会话无效");
                continue;
            }
            if request_header(&req, "Content-Type") != Some("application/json")
                || !req
                    .body_length()
                    .is_some_and(|n| (1..=MAX_BODY).contains(&n))
            {
                error(req, 400, "请求格式或大小无效");
                continue;
            }
            let Ok(action) =
                serde_json::from_reader::<_, Action>(req.as_reader().take(MAX_BODY as u64 + 1))
            else {
                error(req, 400, "操作或参数无效");
                continue;
            };
            if matches!(action, Action::Stop {}) {
                reply(
                    req,
                    Response::from_data(br#"{"ok":true}"#.to_vec()).boxed(),
                    JSON,
                );
                // Let the browser consume the final acknowledgement before
                // process exit tears down tiny_http's keep-alive connections.
                thread::sleep(Duration::from_millis(200));
                break;
            }
            if let Err(
                mpsc::TrySendError::Full((req, _)) | mpsc::TrySendError::Disconnected((req, _)),
            ) = send.try_send((req, action))
            {
                error(req, 429, "本地工作台忙，请稍后重试");
            }
        }
        Ok(())
    })?;
    Ok(json!({"stopped":true}))
}
