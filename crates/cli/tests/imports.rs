//! All inputs are synthetic. In particular these tests never read a host's
//! history or create a Codex session.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};
use tempfile::TempDir;

struct Test {
    _temp: TempDir,
    source: PathBuf,
    home: PathBuf,
}
impl Test {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("synthetic-input");
        fs::create_dir(&source).unwrap();
        let home = tmp.path().join("private-vault");
        let fixture = Self {
            _temp: tmp,
            source,
            home,
        };
        let status = Command::new(env!("CARGO_BIN_EXE_zhifu"))
            .arg("--home")
            .arg(&fixture.home)
            .arg("init")
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stderr)
        );
        fixture
    }
    fn call(&self, args: &[&str], payload: Option<&Value>) -> Output {
        let mut process = Command::new(env!("CARGO_BIN_EXE_zhifu"))
            .arg("--home")
            .arg(&self.home)
            .arg("imports")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(data) = payload {
            process
                .stdin
                .take()
                .unwrap()
                .write_all(data.to_string().as_bytes())
                .unwrap();
        }
        process.wait_with_output().unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        decode(self.call(args, None))
    }
    fn allow(&self, args: &[&str]) -> Value {
        let mut cmd = vec![
            "allow",
            "--project",
            "lab",
            "--path",
            self.source.to_str().unwrap(),
        ];
        cmd.extend(args);
        self.ok(&cmd)
    }
    fn submit(&self, data: &Value) -> Value {
        decode(self.call(&["submit"], Some(data)))
    }
}

fn decode(o: Output) -> Value {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

const DISCOVER: &[&str] = &["discover", "--project", "lab"];
const PREVIEW: &[&str] = &["preview", "--project", "lab"];
const BATCH: &[&str] = &["batch", "--project", "lab", "--host", "synthetic"];

#[test]
fn local_first_redaction_resume_and_idempotent_commit() {
    let f = Test::new();
    let data =
        "实验 A 基准失败 45 ms\npassword=hide-this-value\n/home/secret/data\nemail x@example.org\n";
    fs::write(f.source.join("A.md"), data).unwrap();
    fs::write(
        f.source.join("B.log"),
        "experiment failed\nexperiment failed\n",
    )
    .unwrap();
    fs::write(f.source.join("excluded.md"), "EXCLUDED").unwrap();
    fs::write(f.source.join(".env"), "KEY").unwrap();
    fs::write(f.source.join("credential.json"), "SECRET").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(f.source.join("excluded.md"), f.source.join("escape.md")).unwrap();
    assert!(!f.call(DISCOVER, None).status.success());
    f.allow(&["--exclude", "excluded*"]);
    let p = f.ok(&["discover", "--project", "lab", "--budget", "1"]);
    assert_eq!(p["total"], 1);
    assert_eq!(p["projects"][0]["scan_complete"], false);
    assert!(!f.call(BATCH, None).status.success());
    f.ok(&["pause", "--project", "lab"]);
    assert!(!f.call(DISCOVER, None).status.success());
    f.ok(&["resume", "--project", "lab"]);
    let p = f.ok(DISCOVER);
    assert_eq!(p["projects"][0]["scan_complete"], true);
    assert_eq!(p["total"], 3);
    let preview = f.ok(PREVIEW);
    assert!(!preview.to_string().contains("synthetic-input"));
    assert!(!preview.to_string().contains("failed\\n"));
    f.ok(&[
        "authorize",
        "--project",
        "lab",
        "--host",
        "synthetic",
        "--remote",
    ]);
    f.ok(&["budget", "--project", "lab", "--tokens", "5"]);
    assert!(f.ok(BATCH)["batch"].is_null());
    f.ok(&["budget", "--project", "lab", "--tokens", "2048"]);
    let batch = f.ok(BATCH);
    assert_eq!(batch["remote"], true);
    for private in [
        "x@example.org",
        "EXCLUDED",
        "hide-this",
        "/home/",
        "synthetic-input",
    ] {
        assert!(!batch.to_string().contains(private));
    }
    assert!(!f.call(BATCH, None).status.success());
    f.ok(&["pause", "--project", "lab"]);
    f.ok(&["resume", "--project", "lab"]);
    let batch = f.ok(BATCH);
    let answers:Vec<Value>=batch["items"].as_array().unwrap().iter().map(|it|
        json!({"id":it["id"],"title":"收敛测试","summary":"观测到一次独立的失败，需要重新检查基准。","kind":"experiment","status":"失败"})).collect();
    let submit = json!({"batch":batch["batch"],"items":answers});
    let mut bad = submit.clone();
    bad["items"][0]["summary"] = batch["items"][0]["text"].clone();
    assert!(!f.call(&["submit"], Some(&bad)).status.success());
    bad["items"][0]["summary"] = json!("email x@example.org");
    assert!(!f.call(&["submit"], Some(&bad)).status.success());
    let result = f.submit(&submit);
    assert_eq!(result["created"], 3);
    assert_eq!(result, f.submit(&submit));
    let rescan = f.ok(DISCOVER);
    assert_eq!(rescan["done"], 3);
    assert_eq!(rescan["projects"][0]["unchanged_files"], 2);
    assert!(f.ok(BATCH)["batch"].is_null());
    let vault = zhifu_core::Vault::open(f.home.clone()).unwrap();
    let docs = vault.records().unwrap();
    assert_eq!(docs.len(), 3);
    assert!(vault.all().unwrap().is_empty());
    let raw = serde_json::to_string(&docs).unwrap();
    for hidden in [
        "45 ms",
        "x@example",
        "A.md",
        "synthetic-input",
        "hide-this",
        "experiment failed",
    ] {
        assert!(!raw.contains(hidden));
    }
    let pair: Vec<_> = docs
        .iter()
        .filter(|r| r.fingerprint == zhifu_core::sha("experiment failed"))
        .collect();
    assert_eq!(pair.len(), 2);
    assert_ne!(pair[0].run, pair[1].run);
    drop(vault);
    let deep = f.ok(&[
        "batch",
        "--project",
        "lab",
        "--host",
        "synthetic",
        "--deep",
        "--limit",
        "1",
    ]);
    let previous = deep["items"][0]["previous"].as_str().unwrap();
    let out=f.submit(&json!({"batch":deep["batch"],"items":[{"id":deep["items"][0]["id"],"title":"复盘","summary":"需用相同版本校准样本后再比较。"}]}));
    assert_ne!(out["items"][0]["record"], previous);
    let public_location = f.ok(&["locate", "--project", "lab", "--id", previous]);
    assert_eq!(public_location["total"], 1);
    assert!(!public_location.to_string().contains("synthetic-input"));
    let origin = public_location["items"][0]["origin"].as_str().unwrap();
    let local_location = f.ok(&["locate", "--project", "lab", "--id", origin, "--show-path"]);
    assert!(
        local_location["items"][0]["path"]
            .as_str()
            .unwrap()
            .contains("synthetic-input")
    );
    let candidate = public_location["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        f.ok(&["locate", "--project", "lab", "--id", candidate]),
        public_location
    );
    fs::write(f.source.join("C.txt"), "new observation").unwrap();
    assert_eq!(f.ok(DISCOVER)["pending"], 1);
    let c = f.ok(BATCH);
    f.ok(&["revoke", "--project", "lab"]);
    assert!(
        !f.call(
            &["submit"],
            Some(&json!({"batch":c["batch"],"items":[{"id":c["items"][0]["id"],"skip":true}]}))
        )
        .status
        .success()
    );
    assert!(!f.call(BATCH, None).status.success());
    assert!(!f.call(PREVIEW, None).status.success());
    assert!(
        !f.call(
            &["locate", "--project", "lab", "--id", origin, "--show-path"],
            None
        )
        .status
        .success()
    );
    assert_eq!(fs::read_to_string(f.source.join("A.md")).unwrap(), data);
}

#[test]
fn mapping_selection_budget_and_retry() {
    let f = Test::new();
    let data = json!({"rows":[
        {"from":"user","ref":"r1","body":{"value":"Runtime at eight workers 41 ms"}},
        {"from":"assistant","ref":"r2","body":{"value":"Throughput reduced with larger batches"}},
        {"from":"system","body":{"value":"NEVER_SEND_THIS"}}
    ]});
    fs::write(f.source.join("data.json"), data.to_string()).unwrap();
    fs::write(f.source.join("other.jsonl"), "{invalid json").unwrap();
    f.allow(&[
        "--map",
        "messages=rows",
        "--map",
        "text=body.value",
        "--map",
        "role=from",
        "--map",
        "id=ref",
        "--host",
        "synthetic",
    ]);
    let scan = f.ok(DISCOVER);
    assert_eq!(scan["projects"][0]["scan_failures"], 1);
    assert_eq!(scan["pending"], 2);
    let candidate = f.ok(PREVIEW)["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        f.ok(&["select", "--project", "lab", "--only", "--id", &candidate])["skipped"],
        1
    );
    f.ok(&[
        "budget",
        "--project",
        "lab",
        "--bytes",
        "9",
        "--tokens",
        "150",
    ]);
    let batch = f.ok(BATCH);
    assert_eq!(batch["items"][0]["id"], candidate);
    assert!(batch["bytes"].as_u64().unwrap() <= 9);
    assert!(batch["estimated_tokens"].as_u64().unwrap() <= 150);
    f.submit(&json!({"batch":batch["batch"],"items":[{"id":candidate,"failed":true}]}));
    assert_eq!(f.ok(&["progress"])["failed"], 1);
    assert_eq!(f.ok(&["retry", "--project", "lab"])["pending"], 1);
    let b = f.ok(BATCH);
    f.submit(&json!({"batch":b["batch"],"items":[{"id":candidate,"skip":true}]}));
    f.ok(&["budget", "--project", "lab", "--bytes", "4096"]);
    fs::write(
        f.source.join("other.jsonl"),
        r#"{"from":"user","body":{"value":"third turn"}}"#,
    )
    .unwrap();
    let scan = f.ok(DISCOVER);
    assert_eq!(scan["projects"][0]["scan_failures"], 0);
    assert_eq!(scan["pending"], 1);
}

#[test]
fn oversized_files_use_only_metadata_until_budget_is_raised() {
    let f = Test::new();
    let name = "oversize-document.md";
    let content = "LARGE_SYNTHETIC_MATERIAL_ON_DEVICE";
    fs::write(f.source.join(name), content).unwrap();
    fs::write(f.source.join("opaque-sample.bin"), [7; 256]).unwrap();
    f.allow(&["--host", "synthetic"]);
    let budget = |n: &str| f.ok(&["budget", "--project", "lab", "--bytes", n]);
    budget("8");
    let progress = f.ok(DISCOVER);
    assert_eq!(progress["skipped"], 2);
    assert_eq!(progress["projects"][0]["last_error"], "file_over_budget");
    assert_eq!(progress["projects"][0]["scan_failures"], 2);
    let preview = f.ok(PREVIEW);
    let serialized = preview.to_string();
    for private in [
        name,
        "opaque-sample.bin",
        content,
        &zhifu_core::sha(content),
    ] {
        assert!(!serialized.contains(private));
    }
    let items = preview["items"].as_array().unwrap();
    assert!(items.iter().all(|item| {
        item["metadata_only"] == true
            && item["fingerprint"]
                .as_str()
                .unwrap()
                .starts_with("metadata:")
            && item["chars"] == 0
            && item["locator"] == "file_over_budget"
    }));
    let doc = items.iter().find(|i| i["kind"] == "document").unwrap();
    assert_eq!(doc["source_hash"], zhifu_core::sha(name));
    assert_eq!(doc["bytes"], content.len());
    assert_eq!(
        items.iter().find(|i| i["kind"] == "attachment").unwrap()["bytes"],
        256
    );
    assert!(
        !f.home
            .join("local/evidence")
            .join(format!("{}.txt", doc["id"].as_str().unwrap()))
            .exists()
    );
    assert!(
        !f.call(
            &[
                "select",
                "--project",
                "lab",
                "--id",
                doc["id"].as_str().unwrap()
            ],
            None
        )
        .status
        .success()
    );
    assert!(f.ok(BATCH)["batch"].is_null());
    // A same-sized rewrite cannot affect the metadata-only placeholder.
    let updated = content.to_lowercase();
    fs::write(f.source.join(name), &updated).unwrap();
    f.ok(DISCOVER);
    assert_eq!(f.ok(PREVIEW), preview);
    budget("64");
    let p = f.ok(DISCOVER);
    assert_eq!(p["total"], 2);
    assert_eq!(p["pending"], 1);
    assert_eq!(p["skipped"], 1);
    let expanded = f.ok(PREVIEW);
    assert!(
        expanded["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["fingerprint"] == zhifu_core::sha(&updated) && i["metadata_only"] == false)
    );
    // Tightening the budget again must retire the old pending excerpt.
    budget("8");
    f.ok(DISCOVER);
    assert!(f.ok(BATCH)["batch"].is_null());
    assert_eq!(f.ok(PREVIEW), preview);
    budget("512");
    let p = f.ok(DISCOVER);
    assert_eq!(p["total"], 2);
    assert_eq!(p["projects"][0]["scan_failures"], 0);
    assert_eq!(p["projects"][0]["unchanged_files"], 1);
    assert!(!f.ok(PREVIEW).to_string().contains("metadata:"));
    assert_eq!(f.ok(BATCH)["items"][0]["text"], updated);
}

fn pdf_bytes() -> Vec<u8> {
    let mut s = String::from("%PDF-1.4\n");
    let a = "BT /F1 12 Tf 40 500 Td (Algorithm page one) Tj ET";
    let b = "BT /F1 12 Tf 40 500 Td (Proof page two) Tj ET";
    let objects=[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Length {} >>\nstream\n{}\nendstream",a.len(),a),
        format!("<< /Length {} >>\nstream\n{}\nendstream",b.len(),b),
    ];
    let mut table = "xref\n0 8\n0000000000 65535 f \n".to_owned();
    for (i, obj) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", s.len()));
        s.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, obj));
    }
    let offset = s.len();
    s.push_str(&format!(
        "{table}trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"
    ));
    s.into_bytes()
}

#[test]
fn git_notebook_code_html_pdf_and_attachment() {
    let f = Test::new();
    fs::write(f.source.join("paper.pdf"), pdf_bytes()).unwrap();
    fs::write(
        f.source.join("static.html"),
        "<p>Visible claim</p><script>NEVER_LOAD</script>",
    )
    .unwrap();
    fs::write(
        f.source.join("study.ipynb"),
        json!({"cells":[{"id":"one","cell_type":"code",
        "source":["print(42)"],"outputs":[{"text":["42"],"data":{"text/html":"NEVER_LOAD"}}]}]})
        .to_string(),
    )
    .unwrap();
    fs::write(f.source.join("sample.rs"), "fn main() { panic!(); }").unwrap();
    fs::write(f.source.join("tiny.bin"), [0, 255]).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .current_dir(&f.source)
            .args([
                "-c",
                "user.name=testing",
                "-c",
                "user.email=none@invalid.example",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=.git/none",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    git(&["init", "-q"]);
    git(&["add", "sample.rs"]);
    git(&["commit", "-qm", "benchmark result"]);
    f.allow(&["--git", "--host", "synthetic"]);
    let scan = f.ok(DISCOVER);
    assert_eq!(scan["projects"][0]["scan_failures"], 0, "{scan}");
    assert_eq!(scan["skipped"], 1);
    git(&["commit", "--allow-empty", "-qm", "incremental optimization"]);
    let changed = f.ok(DISCOVER);
    assert_eq!(
        changed["total"].as_u64().unwrap(),
        scan["total"].as_u64().unwrap() + 1
    );
    assert_eq!(changed["projects"][0]["unchanged_files"], 5);
    let data = f.ok(PREVIEW).to_string();
    for key in [
        "page 1",
        "page 2",
        "cell 1",
        "git",
        "code",
        "conversation",
        "attachment",
    ] {
        assert!(data.contains(key), "{key} missing from {data}");
    }
    let batch = f.ok(BATCH).to_string();
    assert!(
        batch.contains("benchmark result")
            && batch.contains("Visible claim")
            && batch.contains("42")
    );
    assert!(!batch.contains("NEVER_LOAD"));
}

#[test]
fn explicit_orphan_branch_anonymous_diff_and_private_file_positions() {
    let f = Test::new();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&f.source)
            .args([
                "-c",
                "user.name=testing",
                "-c",
                "user.email=none@invalid.example",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.hooksPath=.git/none",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(f.source.join("main.txt"), "HEAD_ONLY").unwrap();
    git(&["add", "main.txt"]);
    git(&["commit", "-qm", "HEAD_ONLY"]);
    git(&["switch", "--orphan", "island"]);
    fs::write(f.source.join("counter.rs"), "v1\n").unwrap();
    git(&["add", "counter.rs"]);
    git(&["commit", "-qm", "add counter.rs"]);
    fs::create_dir(f.source.join("internal")).unwrap();
    fs::write(f.source.join("internal/omitted.rs"), "internal\n").unwrap();
    fs::write(f.source.join("counter.rs"), "v2\nnew\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "OMITTED_SUBJECT mixed edit"]);
    fs::write(f.source.join("internal/omitted.rs"), "edited\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "OMITTED_SUBJECT private only"]);
    git(&["switch", "main"]);
    git(&[
        "config",
        "diff.external",
        "zhifu-must-not-invoke-an-external-diff",
    ]);
    let before = git(&["rev-parse", "HEAD"]);
    assert!(
        !f.call(
            &[
                "allow",
                "--project",
                "lab",
                "--path",
                f.source.to_str().unwrap(),
                "--git",
                "--branch",
                "island~1"
            ],
            None
        )
        .status
        .success()
    );
    f.allow(&[
        "--git",
        "--branch",
        "island",
        "--host",
        "synthetic",
        "--exclude",
        "internal/*",
    ]);
    let stats = f.ok(DISCOVER);
    assert_eq!(stats["projects"][0]["scan_failures"], 0, "{stats}");
    assert_eq!(stats["total"], 2);
    let preview = f.ok(PREVIEW);
    let id = preview["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["locator"].as_str().unwrap().contains("+2 -1"))
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let lookup = f.ok(&["locate", "--project", "lab", "--id", id]);
    let batch = f.ok(BATCH);
    let anonymous = format!("{stats} {preview} {lookup} {batch}");
    for marker in [
        "HEAD_ONLY",
        "counter.rs",
        "omitted.rs",
        "OMITTED_SUBJECT",
        "island",
        "synthetic-input",
    ] {
        assert!(!anonymous.contains(marker), "{marker} leaked");
    }
    let local = f.ok(&["locate", "--project", "lab", "--id", id, "--show-path"]);
    assert_eq!(local["items"][0]["branch"], "island");
    assert_eq!(
        local["items"][0]["changes"],
        json!([{"path":"counter.rs","added":2,"removed":1}])
    );
    assert_eq!(before, git(&["rev-parse", "HEAD"]));
    assert_eq!(git(&["status", "--porcelain"]), "");
}
