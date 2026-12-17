use super::*;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Default)]
pub(super) struct Fragment {
    pub kind: String,
    pub locator: String,
    pub text: String,
    pub event: String,
    pub observed: String,
    pub commit: String,
    pub attachment: Option<(String, u64)>,
}
impl Fragment {
    pub fn new(kind: &str, locator: String, text: String) -> Self {
        Self {
            kind: kind.into(),
            locator,
            text,
            ..Default::default()
        }
    }
}

pub(super) fn mapping(fields: &[String]) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for spec in fields {
        let (key, path) = spec
            .split_once('=')
            .context("映射格式为 text=message.content")?;
        ensure!(
            matches!(key, "messages" | "text" | "role" | "id" | "time" | "run")
                && !path.is_empty()
                && path.len() <= 256
                && path.split('.').all(|x| !x.is_empty()
                    && x.chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))),
            "不支持的字段映射"
        );
        ensure!(
            map.insert(key.to_owned(), path.to_owned()).is_none(),
            "映射字段重复"
        );
    }
    Ok(map)
}

pub(super) fn scrub(text: &str) -> String {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)private[_-]?(marker|only)|do[_-]?not[_-]?share|\[private\]|禁止(上传|同步)|仅限本机|BEGIN [A-Z ]*PRIVATE KEY|ZHIFU_JOB"
    ).unwrap()
    });
    static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i)\b(user(name)?|user[_-]?id|account|authorization|cookie|session[_-]?id|credential|password|token|api[_-]?key|secret)\b["'\s]*[:=]|账号[：:]|用户名[：:]"#
    ).unwrap()
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i)https?://[^\s"<>]+|[\w.+-]+@[\w.-]+\.[a-z]{2,}|(?:^|[\s"'=(,，：])(?:[/\\]|[a-z]:[/\\]|\.{1,2}[/\\]|~[/\\]|[\w.-]+[/\\])[\w.\-~:/\\@]+"#
    ).unwrap()
    });
    if PRIVATE.is_match(text) {
        return String::new();
    }
    text.lines()
        .filter(|s| !sensitive(s) && !ACCOUNT.is_match(s) && !s.contains('\0'))
        .map(|s| PATH.replace_all(s, " [已过滤]").into_owned())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

pub(super) fn timestamp(value: &Value) -> String {
    if let Some(n) = value.as_i64() {
        let date = if n > 100000000000 {
            chrono::DateTime::from_timestamp_millis(n)
        } else {
            chrono::DateTime::from_timestamp(n, 0)
        };
        return date.map(|d| d.to_rfc3339()).unwrap_or_default();
    }
    value
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.to_utc().to_rfc3339())
        .unwrap_or_default()
}

fn field<'a>(scope: &Scope, v: &'a Value, key: &str, defaults: &[&str]) -> &'a Value {
    fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
        path.split('.').try_fold(v, |v, k| {
            if let Ok(i) = k.parse::<usize>() {
                v.get(i)
            } else {
                v.get(k)
            }
        })
    }
    if let Some(path) = scope.mapping.get(key) {
        return at(v, path).unwrap_or(&Value::Null);
    }
    defaults
        .iter()
        .find_map(|k| at(v, k).filter(|x| !x.is_null()))
        .unwrap_or(&Value::Null)
}

pub(super) fn strings(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(strings).collect::<String>(),
        Value::Object(m) => ["text", "parts", "content"]
            .iter()
            .find_map(|k| m.get(*k))
            .map(strings)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn event(v: &Value) -> String {
    if v.is_string() || v.is_number() {
        sha(v.to_string())
    } else {
        String::new()
    }
}

fn row(scope: &Scope, v: &Value, loc: String, out: &mut Vec<Fragment>) {
    // Ignore system instructions, tool calls, reasoning, and credentials. In
    // particular, a Codex rollout is never a stream of executable tool calls.
    if let Some(rows) = field(
        scope,
        v,
        "messages",
        &["messages", "conversations", "turns"],
    )
    .as_array()
    {
        for (i, r) in rows.iter().enumerate() {
            row(scope, r, format!("{loc} turn {}", i + 1), out);
        }
        return;
    }
    if let Some(nodes) = v.get("mapping").and_then(Value::as_object) {
        for (i, r) in nodes.values().enumerate() {
            if let Some(msg) = r.get("message").filter(|x| !x.is_null()) {
                row(scope, msg, format!("{loc} turn {}", i + 1), out);
            }
        }
        return;
    }
    let v = match v["type"].as_str() {
        Some("response_item") if v["payload"]["type"] == "message" => &v["payload"],
        Some(
            "session_meta"
            | "event_msg"
            | "turn_context"
            | "reasoning"
            | "response_item"
            | "tool_call"
            | "function_call"
            | "function_call_output",
        ) => return,
        _ => v,
    };
    let role = field(scope, v, "role", &["role", "author.role", "from"])
        .as_str()
        .unwrap_or("");
    if !matches!(
        role,
        "" | "user" | "human" | "assistant" | "agent" | "gpt" | "model" | "用户" | "助手"
    ) {
        return;
    }
    let value = field(
        scope,
        v,
        "text",
        &[
            "text",
            "content",
            "message.content",
            "message",
            "body",
            "value",
            "output",
        ],
    );
    let mut text = strings(value);
    let run = field(scope, v, "run", &["run_id", "runId", "experiment_id"]);
    if text.is_empty() && !scope.mapping.contains_key("text") && role.is_empty() {
        if v.is_string() {
            text = strings(v);
        } else if let Some(m) = v.as_object() {
            for (k, x) in m {
                if matches!(
                    k.as_str(),
                    "status"
                        | "metric"
                        | "metrics"
                        | "baseline"
                        | "error"
                        | "loss"
                        | "result"
                        | "params"
                        | "parameters"
                        | "speedup"
                        | "time_ms"
                        | "duration"
                        | "score"
                        | "accuracy"
                        | "throughput"
                        | "seed"
                ) {
                    text.push_str(&format!("{k}={x}\n"));
                }
            }
        }
    }
    if text.trim().is_empty() {
        return;
    }
    let mut f = Fragment::new(
        if role.is_empty() {
            "log"
        } else {
            "conversation"
        },
        loc,
        text,
    );
    let id = field(scope, v, "id", &["id", "message_id", "event_id", "turn_id"]);
    f.event = if !run.is_null() {
        event(run)
    } else {
        event(id)
    };
    f.observed = timestamp(field(
        scope,
        v,
        "time",
        &["timestamp", "time", "created_at", "create_time"],
    ));
    out.push(f);
}

fn notebook(bytes: &[u8]) -> Result<Vec<Fragment>> {
    let doc: Value = serde_json::from_slice(bytes)?;
    let mut out = vec![];
    for (i, cell) in doc["cells"]
        .as_array()
        .context("invalid notebook")?
        .iter()
        .enumerate()
    {
        let mut text = strings(&cell["source"]);
        if let Some(outputs) = cell["outputs"].as_array() {
            for x in outputs {
                for part in [
                    &x["text"],
                    &x["data"]["text/plain"],
                    &x["ename"],
                    &x["evalue"],
                ] {
                    let s = strings(part);
                    if !s.is_empty() {
                        text.push('\n');
                        text.push_str(&s);
                    }
                }
            }
        }
        if !text.trim().is_empty() {
            let mut f = Fragment::new("notebook", format!("cell {}", i + 1), text);
            if let Some(id) = cell["id"].as_str() {
                f.event = sha(id);
            }
            out.push(f);
        }
    }
    Ok(out)
}

fn html(text: &str) -> String {
    let doc = scraper::Html::parse_document(text);
    doc.root_element()
        .descendants()
        .filter_map(|node| {
            let text = node.value().as_text()?;
            if node
                .ancestors()
                .filter_map(scraper::ElementRef::wrap)
                .any(|e| {
                    matches!(
                        e.value().name(),
                        "script"
                            | "style"
                            | "noscript"
                            | "template"
                            | "head"
                            | "iframe"
                            | "svg"
                            | "form"
                    ) || e.attr("hidden").is_some()
                })
            {
                return None;
            }
            Some(text.trim().to_owned())
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

// A best-effort category for files that cannot be opened within the budget.
// JSON documents are identified as exports until we can inspect actual rows.
pub(super) fn file_kind(ext: &str) -> &'static str {
    match ext {
        "ipynb" => "notebook",
        "pdf" | "tex" => "paper",
        "json" | "jsonl" | "ndjson" => "export",
        "html" | "htm" => "conversation",
        "md" | "markdown" | "rst" | "txt" => "document",
        "log" | "csv" | "tsv" => "log",
        "py" | "rs" | "go" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "cu" | "jl" | "r" | "m"
        | "js" | "ts" | "tsx" | "java" | "lean" | "scala" | "cs" | "kt" | "sql" | "sh" | "ps1"
        | "rb" | "zig" => "code",
        _ => "attachment",
    }
}

pub(super) fn file(s: &Scope, ext: &str, bytes: &[u8]) -> Result<Vec<Fragment>> {
    if ext == "ipynb" {
        return notebook(bytes);
    }
    if ext == "pdf" {
        // Never run embedded actions or external converters. Image-only PDFs
        // are fingerprinted attachments when no text layer is available.
        let pages = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(bytes))
            .map_err(|_| anyhow::anyhow!("pdf parse failed"))??;
        let pages: Vec<_> = pages
            .into_iter()
            .enumerate()
            .filter(|(_, s)| !s.trim().is_empty())
            .map(|(i, text)| Fragment::new("paper", format!("page {}", i + 1), text))
            .collect();
        if !pages.is_empty() {
            return Ok(pages);
        }
    }
    let kind = file_kind(ext);
    if kind == "attachment" || ext == "pdf" {
        return Ok(vec![Fragment {
            attachment: Some((sha(bytes), bytes.len() as u64)),
            ..Fragment::new("attachment", "object 1".into(), String::new())
        }]);
    }
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    let mut out = vec![];
    match ext {
        "json" => {
            let data: Value = serde_json::from_str(text)?;
            if let Some(a) = data.as_array() {
                for (i, r) in a.iter().enumerate() {
                    row(s, r, format!("record {}", i + 1), &mut out);
                }
            } else {
                row(s, &data, "record 1".into(), &mut out);
            }
        }
        "jsonl" | "ndjson" => {
            for (i, line) in text
                .lines()
                .enumerate()
                .filter(|(_, x)| !x.trim().is_empty())
            {
                row(
                    s,
                    &serde_json::from_str(line)?,
                    format!("line {}", i + 1),
                    &mut out,
                );
            }
        }
        "html" | "htm" => out.push(Fragment::new(
            "conversation",
            "document 1".into(),
            html(text),
        )),
        "log" | "csv" | "tsv" => {
            for (i, line) in text
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
            {
                out.push(Fragment::new(
                    "log",
                    format!("line {}", i + 1),
                    line.to_owned(),
                ));
            }
        }
        _ => {
            let mut start = 1;
            let mut buffer = String::new();
            for (i, line) in text.lines().enumerate() {
                if !buffer.is_empty()
                    && (buffer.len() > 12000 || (line.starts_with("## ") && kind == "document"))
                {
                    out.push(Fragment::new(
                        kind,
                        format!("lines {start}-{i}"),
                        std::mem::take(&mut buffer),
                    ));
                    start = i + 1;
                }
                buffer.push_str(line);
                buffer.push('\n');
            }
            if !buffer.is_empty() {
                out.push(Fragment::new(
                    kind,
                    format!("lines {start}-{}", text.lines().count()),
                    buffer,
                ));
            }
        }
    }
    Ok(out)
}
