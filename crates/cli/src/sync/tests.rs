use super::*;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener},
    thread,
};
use uuid::Uuid;

#[test]
fn response_retry_handles_a_dropped_body() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let handle = thread::spawn(move || -> std::io::Result<()> {
        for (status, data) in [("200 OK", "x"), ("200 OK", "ok"), ("403 Forbidden", "x")] {
            // An empty connectivity probe must not consume a test response.
            let (mut socket, mut input) = loop {
                let (socket, _) = listener.accept()?;
                socket.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
                let mut input = BufReader::new(socket.try_clone()?);
                let mut line = String::new();
                input.read_line(&mut line)?;
                if !line.starts_with("GET /sync-test ") {
                    continue;
                }
                loop {
                    line.clear();
                    if input.read_line(&mut line)? == 0 || line == "\r\n" {
                        break;
                    }
                }
                break (socket, input);
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{data}"
            );
            socket.write_all(reply.as_bytes())?;
            let _ = socket.shutdown(Shutdown::Write);
            let _ = input.read_to_end(&mut Vec::new());
        }
        Ok(())
    });
    let client = Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()?;
    let request = || client.get(format!("http://{addr}/sync-test"));
    let (_, data) = auth::fetch(request())?;
    assert_eq!(data, b"ok");
    // A truncated 403 must revoke access immediately, even without a body.
    let error = auth::fetch(request()).unwrap_err();
    assert!(error.is::<auth::AccessDenied>());
    handle.join().unwrap()?;
    Ok(())
}

#[test]
fn same_capture_on_two_machines() -> Result<()> {
    let local = Note::new("source", "计算", "未收敛");
    let mut remote = local.clone();
    remote.updated = "2001-01-01T00:00:00Z".into();
    let r = reconcile::resolve(Some(&local), &remote, true, || panic!())?;
    assert!(r.writes.is_empty());
    Ok(())
}

// The ignored end-to-end test needs a disposable local instance. It creates
// an invited user on each run, and keeps no credentials on disk.
fn account(server: &str, session: Value) -> Result<Api> {
    let mut headers = HeaderMap::new();
    let mut secret =
        HeaderValue::from_str(&format!("Bearer {}", session["token"].as_str().unwrap()))?;
    secret.set_sensitive(true);
    headers.insert(AUTHORIZATION, secret);
    Ok(Api {
        http: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(headers)
            .build()?,
        server: server.to_owned(),
        id: session["user"]["id"].as_str().unwrap().into(),
    })
}

fn fixture() -> Result<(Api, Api)> {
    let server = auth::base(&env::var("ZHIFU_TEST_SYNC_URL")?)?;
    ensure!(
        server.starts_with("http://127.0.0.1:"),
        "需要独立的本地测试服务器"
    );
    let bare = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let admin = account(
        &server,
        bare.post(format!("{server}/auth/login"))
            .json(
                &json!({"username":"admin","password":env::var("ZHIFU_TEST_SYNC_ADMIN_PASSWORD")?}),
            )
            .send()?
            .error_for_status()?
            .json()?,
    )?;
    let invite: Value = admin
        .http
        .post(format!("{server}/admin/invites"))
        .send()?
        .error_for_status()?
        .json()?;
    let user=account(&server,bare.post(format!("{server}/auth/register"))
        .json(&json!({"username":Uuid::new_v4().to_string(),"password":Uuid::new_v4().to_string(),"invite":invite["invite"]}))
        .send()?.error_for_status()?.json()?)?;
    Ok((admin, user))
}

#[test]
#[ignore = "needs a disposable local service with ZHIFU_TEST_SYNC_URL and ZHIFU_TEST_SYNC_ADMIN_PASSWORD"]
fn private_two_devices() -> Result<()> {
    let (admin, api) = fixture()?;
    let test = tempfile::tempdir()?;
    let a = Vault::init(test.path().join("A"))?;
    let b = Vault::init(test.path().join("B"))?;
    let limit = Limits::default();
    let sync = |v: &Vault| synchronize(v, &api, &limit, None, false);
    let mut n = Note::new("knowledge", "诊断", "a\nb\nc\nd\ne\n");
    n.project = "P".into();
    let chunk = 1024 * 1024;
    let bytes = vec![3u8; chunk + 255];
    let file = a.attach("数据.bin", &bytes[..])?;
    n.attachments.push(file.clone());
    let mut other = Note::new("knowledge", "未选择的项目", "不会随 P 同步");
    other.project = "Q".into();
    a.apply(vec![n.clone(), other.clone()], "seed")?;
    let mut limited = Limits::default();
    limited.projects.insert("P".into(), 1);
    let first = synchronize(&a, &api, &limited, Some("P"), false)?;
    assert_eq!(first["pushed"], 1);
    assert_eq!(first["transfers"]["skipped"][0], file.sha256);
    assert_eq!(sync(&b)?["transfers"]["missing"][0], file.sha256);
    assert!(b.get(&other.id).is_err());
    assert!(synchronize(&a, &admin, &limit, None, false).is_err());
    let search: Value = auth::get_json(api.http.get(api.url("notes")).query(&[("q", "诊断")]))?;
    assert_eq!(search["total"], 1);
    let replay: Revision = auth::get_json(
        api.http
            .post(api.url("notes"))
            .json(&json!({"base":0,"note":n})),
    )?;
    assert_eq!(replay.revision, 1);

    // The cloud has only metadata. An explicit restore can reuse the verified
    // local object without uploading it or reporting it missing.
    let restored_here = restore(&a, &api, &limit, &n.id, 1)?;
    assert_eq!(restored_here["transfers"]["missing"], json!([]));
    // Simulate failure creating the first Git journal after receiving a
    // remote page. The owner must already be bound, the cursor still at zero.
    let interrupted = Vault::init(test.path().join("interrupted"))?;
    fs::create_dir(interrupted.root.join("state/pending.json"))?;
    assert!(sync(&interrupted).is_err());
    assert_eq!(Progress::read(&interrupted)?.unwrap().cursor, 0);
    assert!(Progress::load(&interrupted, &admin).is_err());
    fs::remove_dir(interrupted.root.join("state/pending.json"))?;
    assert_eq!(sync(&interrupted)?["pulled"], 1);

    // Stop after the first uploaded block, replay it, then let the CLI resume.
    let url = api.url(&format!("objects/{}", file.sha256));
    for _ in 0..2 {
        let part: Value = auth::get_json(
            api.http
                .put(&url)
                .query(&[("size", file.size), ("offset", 0)])
                .body(bytes[..chunk].to_vec()),
        )?;
        assert_eq!(part["received"], chunk);
    }
    assert_eq!(api.http.get(&url).send()?.status(), StatusCode::NOT_FOUND);
    assert_eq!(sync(&a)?["transfers"]["uploaded"], 1);
    assert_eq!(api.http.get(&url).send()?.bytes()?.as_ref(), &bytes);
    for path in [
        format!("notes/{}", n.id),
        format!("notes/{}/history", n.id),
        format!("objects/{}", file.sha256),
        format!("objects/{}/status", file.sha256),
    ] {
        assert_eq!(
            admin.http.get(admin.url(&path)).send()?.status(),
            StatusCode::NOT_FOUND
        );
    }
    let bad = api.url(&format!("objects/{}", sha([7u8])));
    assert_eq!(
        api.http
            .put(format!("{bad}?size=1&offset=0"))
            .body(vec![1u8])
            .send()?
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        api.http.get(format!("{bad}/status")).send()?.status(),
        StatusCode::NOT_FOUND
    );

    let mut partial = bytes[..chunk].to_vec();
    partial.extend([19u8, 20]);
    atomic(
        &state_path(&b).join(format!("downloads/{}.part", file.sha256)),
        partial,
    )?;
    assert_eq!(sync(&b)?["transfers"]["downloaded"], 1);
    assert_eq!(fs::read(b.object(&file.sha256)?)?, bytes);
    assert_eq!(b.get(&other.id)?, other);
    assert_eq!(sync(&b)?["pulled"], 0);

    let mut edit = a.get(&n.id)?;
    edit.body = "left\nb\nc\nd\ne\n".into();
    a.apply(vec![edit], "edit A")?;
    let mut edit = b.get(&n.id)?;
    edit.body = "a\nb\nc\nd\nright\n".into();
    b.apply(vec![edit], "edit B")?;
    sync(&a)?;
    assert_eq!(sync(&b)?["merged"], 1);
    sync(&a)?;
    assert_eq!(a.get(&n.id)?.body, "left\nb\nc\nd\nright\n");
    let mut deletion = a.get(&n.id)?;
    deletion.deleted = true;
    a.apply(vec![deletion], "delete A")?;
    let mut edit = b.get(&n.id)?;
    edit.body = "new evidence".into();
    b.apply(vec![edit], "offline edit B")?;
    sync(&a)?;
    let outcome = sync(&b)?;
    let copy = outcome["conflicts"][0]
        .as_str()
        .context("no conflict copy")?;
    sync(&a)?;
    assert!(a.get(&n.id)?.deleted && b.get(&n.id)?.deleted);
    assert_eq!(a.get(copy)?.body, "new evidence");
    let history: Value = auth::get_json(api.http.get(api.url(&format!("notes/{}/history", n.id))))?;
    assert_eq!(history["total"], 4);
    let restored = restore(&a, &api, &limit, &n.id, 1)?;
    assert_eq!(a.get(restored["id"].as_str().unwrap())?.body, n.body);
    assert!(a.get(&n.id)?.deleted);
    let target = test.path().join("recovery");
    recover(&b, &api, &target)?;
    assert!(recover(&b, &api, &target).is_err());
    let recovered = Vault::open(target)?;
    assert_eq!(recovered.get(copy)?.body, "new evidence");
    assert_eq!(fs::read(recovered.object(&file.sha256)?)?, bytes);
    assert_eq!(auth::info(&recovered)?["logged_in"], false);

    // Only one of two competing edits may commit at the same base revision.
    let base = Progress::load(&b, &api)?.bases[&other.id].revision;
    let commit = |title: &str| {
        let mut candidate = other.clone();
        candidate.title = title.into();
        api.http
            .post(api.url("notes"))
            .json(&json!({"base":base,"note":candidate}))
            .send()
            .unwrap()
            .status()
            .as_u16()
    };
    let mut results = thread::scope(|s| {
        let left = s.spawn(|| commit("left"));
        let right = s.spawn(|| commit("right"));
        [left.join().unwrap(), right.join().unwrap()]
    });
    results.sort();
    assert_eq!(results, [200, 409]);
    let first = api.delta(0, None, 1)?;
    assert_eq!(first.items.len(), 1);
    let rest = api.delta(first.cursor, Some(first.head), 100)?;
    assert_eq!(rest.cursor, first.head);
    assert!(
        rest.items
            .iter()
            .all(|r| r.note.id != first.items[0].note.id)
    );
    admin
        .http
        .patch(format!("{}/admin/users/{}", admin.server, api.id))
        .json(&json!({"quota_bytes":1}))
        .send()?
        .error_for_status()?;
    assert_eq!(
        api.http
            .put(format!("{bad}?size=1&offset=0"))
            .body(vec![7u8])
            .send()?
            .status(),
        StatusCode::INSUFFICIENT_STORAGE
    );
    assert!(sync(&a).is_err());
    assert_eq!(a.get(restored["id"].as_str().unwrap())?.body, n.body);
    Ok(())
}
