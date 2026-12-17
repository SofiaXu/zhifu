use super::*;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
use zhifu_core::atomic;

#[derive(Subcommand)]
pub enum SemanticCmd {
    /// Explicit one-time download with pinned SHA-256 checks
    Install,
    /// Validate and enable a pre-populated offline model
    Enable,
    Disable,
    Status,
    /// Remove derived vector data without touching records
    Rebuild,
}

fn invoke(v: &Vault, op: &str, data: &Value) -> Result<Value> {
    let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args([
            "-E",
            "-P",
            "-X",
            "utf8",
            "-c",
            include_str!("../../../scripts/semantic.py"),
        ])
        .arg(&v.root)
        .arg(op)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Python 3 runtime missing")?;
    let write = child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(data)?);
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "E5 unavailable. Check model digest, connection during install, and Python numpy, tokenizers, onnxruntime."
    );
    write?;
    Ok(serde_json::from_slice(&out.stdout)?)
}
pub fn scores(v: &Vault, query: &str, items: &[Value]) -> Result<Option<Vec<f64>>> {
    if query.is_empty() || items.is_empty() || !v.root.join("state/semantic-v1.json").exists() {
        return Ok(None);
    }
    let passages = items
        .iter()
        .map(|i| {
            let text = format!(
                "{} {}",
                i["title"].as_str().unwrap_or(""),
                i["body"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(1800)
                    .collect::<String>()
            );
            (i["space"] != "team", text)
        })
        .collect::<Vec<_>>();
    let scores: Vec<f64> = serde_json::from_value(invoke(
        v,
        "score",
        &json!({"query":query,"passages":passages}),
    )?)?;
    ensure!(scores.len() == items.len(), "invalid semantic response");
    Ok(Some(scores))
}
pub fn run(v: &Vault, c: SemanticCmd) -> Result<Value> {
    let file = v.root.join("state/semantic-v1.json");
    match c {
        SemanticCmd::Enable | SemanticCmd::Install => {
            let info = invoke(
                v,
                if matches!(c, SemanticCmd::Install) {
                    "install"
                } else {
                    "verify"
                },
                &Value::Null,
            )?;
            atomic(&file, serde_json::to_vec(&info)?)?;
        }
        SemanticCmd::Disable => {
            if file.try_exists()? {
                fs::remove_file(&file)?;
            }
        }
        SemanticCmd::Rebuild => {
            let cache = v.root.join("index/semantic.sqlite");
            if cache.try_exists()? {
                fs::remove_file(&cache)?;
            }
        }
        SemanticCmd::Status => {}
    }
    let info = if file.exists() {
        serde_json::from_slice(&fs::read(&file)?)?
    } else {
        Value::Null
    };
    Ok(json!({"enabled":!info.is_null(),"engine":info}))
}
