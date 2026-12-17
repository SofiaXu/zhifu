//! Only the stdio handshake and two read-only, paged history calls are sent.
//! Never read Codex session files, auth files, or the host state database.
use super::*;
use parse::Fragment;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

pub(super) struct Client {
    child: Child,
    stdin: ChildStdin,
    output: Receiver<Value>,
    deadline: Instant,
    id: u64,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn executable(source: &Path) -> Result<PathBuf> {
    let path = std::env::var_os("PATH").context("codex not on PATH")?;
    #[cfg(windows)]
    let names = ["codex.exe", "codex.cmd"];
    #[cfg(not(windows))]
    let names = ["codex"];
    for dir in std::env::split_paths(&path).filter(|p| p.is_absolute()) {
        for name in names {
            let path = dir.join(name);
            if path.is_file() && !path.canonicalize()?.starts_with(source) {
                return Ok(path);
            }
        }
    }
    bail!("Codex App Server unavailable")
}

impl Client {
    pub(super) fn start(scope: &Path, start: Instant, seconds: u64) -> Result<Self> {
        let mut child = Command::new(executable(scope)?)
            .arg("app-server")
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().context("Codex stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().context("Codex stdout")?);
        let (tx, output) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                if stdout
                    .by_ref()
                    .take(16 * 1024 * 1024)
                    .read_until(b'\n', &mut line)
                    .is_err()
                    || !line.ends_with(b"\n")
                {
                    break;
                }
                if let Ok(value) = serde_json::from_slice(&line)
                    && tx.send(value).is_err()
                {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            stdin,
            output,
            deadline: start + Duration::from_secs(seconds),
            id: 0,
        };
        client.call(
            "initialize",
            json!({"clientInfo":{"name":"zhifu","title":"Zhifu","version":"0.1.0"}}),
        )?;
        client.send(json!({"method":"initialized"}))?;
        Ok(client)
    }
    fn send(&mut self, request: Value) -> Result<()> {
        serde_json::to_writer(&mut self.stdin, &request)?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;
        Ok(())
    }
    fn call(&mut self, method: &str, args: Value) -> Result<Value> {
        self.id += 1;
        self.send(json!({"id":self.id,"method":method,"params":args}))?;
        let end = self.deadline.min(Instant::now() + Duration::from_secs(20));
        loop {
            let result = self
                .output
                .recv_timeout(end.saturating_duration_since(Instant::now()))?;
            if result["id"] != self.id {
                continue;
            }
            return result
                .get("result")
                .cloned()
                .context("Codex history call failed");
        }
    }
    pub(super) fn next(
        &mut self,
        root: &Path,
        cursor: &mut Cursor,
    ) -> Result<Option<(String, Fragment)>> {
        read_turn(root, cursor, |method, params| self.call(method, params))
    }
}

fn display_path(root: &Path) -> String {
    let raw = root.to_string_lossy();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
}
fn matches_cwd(root: &Path, cwd: &str) -> bool {
    let path = if cwd.starts_with("file:") {
        let Some(path) = reqwest::Url::parse(cwd)
            .ok()
            .and_then(|u| u.to_file_path().ok())
        else {
            return false;
        };
        path
    } else {
        PathBuf::from(cwd)
    };
    let a = display_path(root);
    let b = display_path(&path);
    if cfg!(windows) {
        a.replace('\\', "/")
            .eq_ignore_ascii_case(&b.replace('\\', "/"))
    } else {
        a == b
    }
}
fn advance(c: &mut Cursor, next: Option<String>) {
    c.thread = next;
    c.turn = None;
    c.turn_number = 0;
    if c.thread.is_none() {
        if c.archived {
            c.stage = 3;
        } else {
            c.archived = true;
        }
    }
}

fn read_turn(
    root: &Path,
    c: &mut Cursor,
    mut call: impl FnMut(&str, Value) -> Result<Value>,
) -> Result<Option<(String, Fragment)>> {
    let page = call(
        "thread/list",
        json!({"cwd":display_path(root),"limit":1,"cursor":c.thread,
        "archived":c.archived,"sortKey":"created_at","sortDirection":"asc",
        "sourceKinds":["cli","vscode","exec","appServer"],"modelProviders":[],"useStateDbOnly":true}),
    )?;
    ensure!(
        page["data"].is_array(),
        "Codex thread pagination unavailable"
    );
    let next = page["nextCursor"].as_str().map(str::to_owned);
    let thread = &page["data"][0];
    if !thread["cwd"].as_str().is_some_and(|d| matches_cwd(root, d)) {
        advance(c, next);
        return Ok(None);
    }
    let id = thread["id"].as_str().context("missing thread ID")?;
    let turns = call(
        "thread/turns/list",
        json!({"threadId":id,"cursor":c.turn,"limit":1,
        "sortDirection":"asc","itemsView":"full"}),
    )?;
    ensure!(
        turns["data"].is_array(),
        "Codex turn pagination unavailable"
    );
    let turn = &turns["data"][0];
    c.turn_number += 1;
    let mut text = vec![];
    for item in turn["items"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("userMessage") => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if part["type"] == "text" {
                        text.push(parse::strings(&part["text"]));
                    }
                }
            }
            Some("agentMessage") if item["phase"] != "commentary" => {
                text.push(parse::strings(&item["text"]))
            }
            _ => {}
        }
    }
    let mut f = Fragment::new("codex", format!("turn {}", c.turn_number), text.join("\n"));
    f.event = turn["id"].as_str().map(sha).unwrap_or_default();
    f.observed = parse::timestamp(&turn["startedAt"]);
    c.turn = turns["nextCursor"].as_str().map(str::to_owned);
    if c.turn.is_none() {
        advance(c, next);
    }
    if f.text.is_empty() {
        return Ok(None);
    }
    Ok(Some((format!("codex:{id}"), f)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paged_codex_scope_and_messages() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut cursor = Cursor::default();
        let mut methods = vec![];
        let (_, entry) = read_turn(root, &mut cursor, |m, p| {
            methods.push(m.to_owned());
            if m == "thread/list" {
                assert_eq!(p["cwd"], display_path(root));
                assert_eq!(p["useStateDbOnly"], true);
                return Ok(json!({"data":[{"id":"thread-1","cwd":root}]}));
            }
            Ok(json!({"data":[{"id":"turn-1","items":[
                {"type":"userMessage","content":[{"type":"text","text":"条件"}]},
                {"type":"agentMessage","text":"结果"},{"type":"reasoning","text":"private"},
                {"type":"commandExecution","command":"blocked"}]}],"nextCursor":"older"}))
        })?
        .unwrap();
        assert_eq!(entry.text, "条件\n结果");
        assert_eq!(methods, ["thread/list", "thread/turns/list"]);
        assert_eq!(cursor.turn.as_deref(), Some("older"));
        assert!(
            read_turn(root, &mut cursor, |m, _| {
                assert_eq!(m, "thread/list");
                Ok(json!({"data":[{"id":"foreign","cwd":"other"}]}))
            })?
            .is_none()
        );
        Ok(())
    }
}
