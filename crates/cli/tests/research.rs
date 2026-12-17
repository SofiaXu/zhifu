use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use zhifu_core::Vault;

#[test]
fn scoped_recall_and_replay_after_interruption() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("sample");
    let project = temp.path().join("bench");
    fs::create_dir(&project).unwrap();
    let call = |args: &[&str], data: &str| cli(&root, args, data, true);
    call(&["init"], "");
    let r = zhifu_core::Record {
        schema: 1,
        kind: "experiment".into(),
        project: "bench".into(),
        title: "矩阵分块".into(),
        summary: "原始计时过短，结果偏差很大。".into(),
        run: "first".into(),
        status: "失败".into(),
        origin: zhifu_core::sha("fixture"),
        fingerprint: zhifu_core::sha("data"),
        ..Default::default()
    };
    let data = serde_json::to_vec(&vec![&r]).unwrap();
    let pending = root.join("state/research.pending");
    fs::create_dir_all(root.join("vault/research")).unwrap();
    fs::write(&pending, &data).unwrap();
    let report = call(&["doctor"], "");
    assert_eq!(report["research_records"], 1);
    assert!(!pending.exists());
    fs::write(&pending, &data).unwrap();
    assert_eq!(call(&["doctor"], "")["head"], report["head"]);
    let prompt =
        json!({"hook_event_name":"UserPromptSubmit","prompt":"如何优化矩阵分块","cwd":project})
            .to_string();
    assert_eq!(call(&["hook"], &prompt), json!({}));
    call(
        &["project", "allow", "bench", project.to_str().unwrap()],
        "",
    );
    assert!(call(&["hooks-config"], "")["hooks"]["UserPromptSubmit"].is_null());
    assert!(call(&["hooks-config", "--recall"], "")["hooks"]["UserPromptSubmit"].is_array());
    let hint = call(&["hook"], &prompt).to_string();
    assert!(hint.contains(&r.id()) && hint.contains("相似失败") && !hint.contains("原始计时"));
    assert_eq!(
        call(&["hook"], &prompt.replace("如何", "ZHIFU_JOB ")),
        json!({})
    );
    assert_eq!(
        call(&["hook"], &prompt.replace("如何", "api_key=private ")),
        json!({})
    );
    assert_eq!(call(&["doctor"], "")["head"], report["head"]);
}

#[test]
fn public_references_not_credentials() {
    assert!(!zhifu_core::sensitive("https://arxiv.org/abs/1234.567"));
    assert!(zhifu_core::sensitive("src at D:\\secret\\paper.pdf"));
    assert!(zhifu_core::sensitive("https://name:password@example.com"));
    assert!(zhifu_core::sensitive("token = SECRET"));
}
fn cli(root: &Path, args: &[&str], data: &str, ok: bool) -> Value {
    let mut p = Command::new(env!("CARGO_BIN_EXE_zhifu"))
        .args(args)
        .env("ZHIFU_HOME", root)
        .env_remove("ZHIFU_BRIDGE_CWD")
        .env_remove("ZHIFU_MAINTENANCE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin.take().unwrap().write_all(data.as_bytes()).unwrap();
    let o = p.wait_with_output().unwrap();
    assert_eq!(
        ok,
        o.status.success(),
        "{args:?} {} {}",
        String::from_utf8_lossy(&o.stderr),
        String::from_utf8_lossy(&o.stdout)
    );
    serde_json::from_slice(if ok { &o.stdout } else { &o.stderr }).unwrap()
}
#[test]
fn research_and_correction() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("知 府");
    let call = |args: &[&str], s: &str| cli(&root, args, s, true);
    call(&["init"], "");
    let capture = |event: &str, body: &str| {
        call(
            &[
                "capture",
                "--title",
                "优化步骤",
                "--project",
                "代数",
                "--event",
                event,
            ],
            body,
        )
    };
    let paper = capture("paper", "论文第 2 页，数学证明需要引理 A，尚有缺口。");
    assert_eq!(
        true,
        capture("paper", "论文第 2 页，数学证明需要引理 A，尚有缺口。")["duplicate"]
    );
    let f1 = capture("1", "相同输入，未提速");
    let f2 = capture("2", "相同输入，未提速");
    assert_ne!(f1["source"], f2["source"]);
    let win = capture("3", "基准数据显示提速 12%");
    let mut proposal = json!({"title":"矩阵优化","body":"两次失败，一次提速 12%。证明仍有缺口。","sources":[paper["inbox"],f1["inbox"],f2["inbox"],win["inbox"]],"status":"实验支持","tags":["线代"]});
    let first = call(&["organize"], &proposal.to_string())["note"].clone();
    let id = first["id"].as_str().unwrap();
    assert_eq!(4, first["links"].as_array().unwrap().len());
    assert!(
        call(&["search", "--kind", "inbox"], "")
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        1,
        call(&["search", "数学证明"], "").as_array().unwrap().len()
    );
    let dep = json!({"title":"后续决策","body":"暂时启用","sources":[win["source"]],"status":"待验证","links":[{"rel":"依赖","target":id}]});
    let other = call(&["organize"], &dep.to_string())["note"].clone();
    let rev = Vault::open(root.clone()).unwrap().head().unwrap();
    let fix = capture("4", "基准计时错误");
    proposal["id"] = json!(id);
    proposal["base"] = first["updated"].clone();
    proposal["sources"] = json!([fix["inbox"]]);
    proposal["body"] = json!("计时有误，撤销性能结论，需要复测。");
    proposal["status"] = json!("已否定");
    let result = call(&["organize"], &proposal.to_string());
    assert_eq!(result["review"][0], other["id"]);
    assert_eq!(result["note"]["links"].as_array().unwrap().len(), 5);
    cli(&root, &["organize"], &proposal.to_string(), false);
    assert_eq!(call(&["show", id, "--rev", &rev], "")["status"], "实验支持");
    assert_eq!(call(&["show", id], "")["status"], "已否定");
    cli(
        &root,
        &["delete", f1["source"].as_str().unwrap()],
        "",
        false,
    );
    assert!(call(&["search", "优化"], "").as_array().unwrap().len() >= 6);
    call(&["maintain", "--topics"], "");
    assert_eq!(call(&["maintain", "--topics"], "")["topics_changed"], 0);
    fs::remove_file(root.join("index/search.sqlite")).unwrap();
    assert_eq!(call(&["search", "计时有误"], "")[0]["id"], id);
    assert_eq!(call(&["team", "publish", "--dry-run"], ""), json!([]));
    call(&["team", "rule", "--tag", "线代"], "");
    let data = call(&["team", "publish", "--dry-run"], "");
    assert_eq!(data.as_array().unwrap().len(), 1);
    assert!(!data.to_string().contains(id));
    assert!(!data.to_string().contains(f1["source"].as_str().unwrap()));
    call(&["delete", id], "");
    call(&["restore", id, &rev], "");
    assert_eq!(call(&["show", id], "")["status"], "实验支持");
}
#[test]
fn project_and_leases() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("db");
    let dir = temp.path().join("project");
    let call = |args: &[&str], s: &str| cli(&root, args, s, true);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("test.md"), "实验结果为三").unwrap();
    fs::write(dir.join(".env.txt"), "secret=foo").unwrap();
    fs::write(dir.join("notes.log"), "API_KEY=testsecret").unwrap();
    call(&["init"], "");
    let ev = json!({"cwd":dir,"hook_event_name":"Stop","turn_id":"ABC","last_assistant_message":"重复的实验显示第一次失败和第二次失败发生在不同条件下，需要分别核验。"});
    call(&["hook"], &ev.to_string());
    assert_eq!(call(&["search"], ""), json!([]));
    call(
        &[
            "project",
            "allow",
            "p",
            dir.to_str().unwrap(),
            "--include",
            ".",
        ],
        "",
    );
    call(&["hook"], &ev.to_string());
    call(&["hook"], &ev.to_string());
    assert_eq!(call(&["scan"], "")["captured"].as_array().unwrap().len(), 1);
    assert_eq!(call(&["scan"], "")["captured"], json!([]));
    assert_eq!(
        call(&["search", "--kind", "inbox"], "")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    call(
        &[
            "schedule",
            "set",
            "daily",
            "--project",
            "p",
            "--when",
            "daily 20:30",
        ],
        "",
    );
    cli(&root, &["schedule", "begin", "daily"], "", false);
    call(&["schedule", "bind", "daily", "mock-scheduler-id"], "");
    let start = call(&["schedule", "begin", "daily"], "");
    cli(&root, &["schedule", "begin", "daily"], "", false);
    call(
        &[
            "schedule",
            "finish",
            "daily",
            start["token"].as_str().unwrap(),
            "--failed",
        ],
        "",
    );
    call(&["schedule", "pause", "daily"], "");
    cli(&root, &["schedule", "begin", "daily"], "", false);
    call(&["schedule", "resume", "daily"], "");
    assert_eq!(call(&["schedule", "begin", "daily"], "")["retry"], true);
    call(&["schedule", "cancel", "daily"], "");
    assert_eq!(call(&["schedule", "list"], ""), json!({}));
}
#[test]
fn replay_and_attachment_integrity() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("store");
    let v = Vault::init(root.clone()).unwrap();
    let mut n = zhifu_core::Note::new("source", "Proof", "a\n---\nb");
    let a = v.attach("raw.bin", b"\0\xfe".as_slice()).unwrap();
    n.attachments.push(a.clone());
    let path = v.object(&a.sha256).unwrap();
    assert!(v.object("../../escape").is_err());
    drop(v);
    let journal = json!({"tx":uuid::Uuid::new_v4().to_string(),"time":zhifu_core::now(),"reason":"Interrupted capture","notes":[n]});
    fs::write(root.join("state/pending.json"), journal.to_string()).unwrap();
    let v = Vault::open(root.clone()).unwrap();
    assert_eq!(v.get(&n.id).unwrap(), n);
    let head = v.head().unwrap();
    drop(v);
    fs::write(root.join("state/pending.json"), journal.to_string()).unwrap();
    assert_eq!(Vault::open(root.clone()).unwrap().head().unwrap(), head);
    fs::write(path, "bad").unwrap();
    assert_eq!(
        cli(&root, &["maintain"], "", true)["issues"][0]["missing_or_damaged"],
        a.sha256
    );
}
