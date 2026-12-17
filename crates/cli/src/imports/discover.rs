use super::*;
use parse::Fragment;
use regex::RegexSet;
use std::{io::Read, process::Command, time::Instant};
use uuid::Uuid;

struct Meter {
    start: Instant,
    items: usize,
    bytes: u64,
    seconds: u64,
}
impl Meter {
    fn available(&self) -> bool {
        self.items > 0 && self.bytes > 0 && self.start.elapsed().as_secs() < self.seconds
    }
}

fn allowed(path: &Path, excluded: &RegexSet) -> bool {
    let name = path.to_string_lossy().replace('\\', "/").to_lowercase();
    !path.components().any(|p| {
        let n = p.as_os_str().to_string_lossy().to_lowercase();
        n.starts_with('.')
            || matches!(
                n.as_str(),
                "target"
                    | "node_modules"
                    | "dist"
                    | "vendor"
                    | "venv"
                    | "__pycache__"
                    | "credentials"
                    | "secrets"
                    | "keychain"
                    | "tokens"
                    | "auth.json"
            )
            || [
                "password",
                "secret",
                "credential",
                "cookie",
                "id_rsa",
                "id_ed25519",
                "token.",
            ]
            .iter()
            .any(|k| n.contains(k))
            || [".pem", ".key", ".p12", ".pfx", ".keystore", ".env", ".kdbx"]
                .iter()
                .any(|e| n.ends_with(e))
    }) && !excluded.is_match(&name)
}

fn patterns(rules: &[String]) -> Result<RegexSet> {
    let patterns = rules.iter().map(|p| {
        let p = p.replace('\\', "/").to_lowercase();
        let p = regex::escape(p.trim_matches('/'))
            .replace("\\*", ".*")
            .replace("\\?", ".");
        format!("(?:^|/){p}(/|$)")
    });
    Ok(RegexSet::new(patterns)?)
}

fn files(
    root: &Path,
    at: &Path,
    excluded: &RegexSet,
    out: &mut Vec<PathBuf>,
    meter: &Meter,
) -> Result<()> {
    for entry in fs::read_dir(at)? {
        ensure!(
            meter.available(),
            "盘点目录超时，请增加时间预算或缩小授权范围"
        );
        let entry = entry?;
        let path = entry.path();
        let rel = path.strip_prefix(root)?;
        if !allowed(rel, excluded) {
            continue;
        }
        let meta = path.symlink_metadata()?;
        if meta.is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                continue;
            }
        }
        if !path.canonicalize()?.starts_with(root) {
            continue;
        }
        if meta.is_dir() {
            if rel.components().count() < 64 {
                files(root, &path, excluded, out, meter)?;
            }
        } else if meta.is_file() && rel.to_str().is_some() {
            out.push(rel.to_owned());
        }
    }
    Ok(())
}

fn score(kind: &str, text: &str) -> i64 {
    let base = match kind {
        "paper" | "notebook" => 60,
        "git" | "log" => 48,
        "conversation" => 42,
        _ => 32,
    };
    let text = text.to_lowercase();
    let hits = [
        "失败",
        "优化",
        "证明",
        "反例",
        "基准",
        "提速",
        "误差",
        "修正",
        "结论",
        "复现",
        "fail",
        "benchmark",
        "proof",
        "speedup",
        "latency",
        "error",
        "loss",
        "improve",
        "regression",
        "counterexample",
    ]
    .iter()
    .filter(|k| text.contains(**k))
    .count() as i64;
    (base + hits * 12).min(100)
}

fn register(
    v: &Vault,
    db: &Connection,
    s: &Scope,
    source: &str,
    fragment: Fragment,
) -> Result<String> {
    let normalized = fragment.text.replace("\r\n", "\n");
    let normalized = normalized.trim();
    let (fingerprint, bytes) = fragment
        .attachment
        .unwrap_or_else(|| (sha(normalized), normalized.len() as u64));
    let text = parse::scrub(normalized);
    let text: String = text.chars().take(8192).collect();
    let key = if fragment.event.is_empty() {
        &fragment.locator
    } else {
        &fragment.event
    };
    // Source keys never leave the local catalog. Hash relative coordinates for
    // stable IDs across machines with different absolute paths.
    let origin = sha(serde_json::to_vec(&(&s.project, &s.repo, source, key))?);
    let id = sha(format!("{origin}/{fingerprint}"));
    if !text.is_empty() {
        let file = directory(v, "evidence")?.join(format!("{id}.txt"));
        if !file.try_exists()? || fs::read(&file)? != text.as_bytes() {
            atomic(&file, text.as_bytes())?;
        }
    }
    db.execute("INSERT INTO items(id,project,source,fingerprint,origin,kind,locator,observed,git_commit,bytes,chars,score,status,seen)
       VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
       ON CONFLICT(id) DO UPDATE SET seen=excluded.seen,active=1,locator=excluded.locator,
          status=CASE WHEN excluded.chars=0 AND items.record IS NULL THEN 'skipped' ELSE items.status END,
          chars=excluded.chars,score=excluded.score",params![
        id,s.project,source,fingerprint,origin,fragment.kind,fragment.locator,fragment.observed,fragment.commit,
        bytes,text.chars().count(),score(&fragment.kind,&text),
        if text.is_empty(){"skipped"}else{"pending"},s.cursor.seen])?;
    Ok(id)
}

fn failure(s: &mut Scope, reason: &str) {
    s.cursor.failures += 1;
    s.cursor.last_error = reason.into();
}

fn file_bytes(path: &Path, size: u64) -> Result<Vec<u8>> {
    // A source may grow while we scan. Never read more than the reserved bytes.
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    (&file).take(size).read_to_end(&mut bytes)?;
    ensure!(
        size == bytes.len() as u64 && file.metadata()?.len() == size,
        "源文件正在变化"
    );
    Ok(bytes)
}

fn scan_files(v: &Vault, db: &Connection, s: &mut Scope, m: &mut Meter) -> Result<()> {
    let mut entries = vec![];
    files(&s.path, &s.path, &patterns(&s.exclude)?, &mut entries, m)?;
    entries.sort_by_cached_key(|p| p.to_string_lossy().replace('\\', "/"));
    for rel in entries {
        let key = rel.to_string_lossy().replace('\\', "/");
        if key < s.cursor.after || (key == s.cursor.after && s.cursor.part == 0) {
            continue;
        }
        if !m.available() {
            return Ok(());
        }
        let path = s.path.join(&rel);
        if key != s.cursor.after {
            s.cursor.part = 0;
        }
        let actual = path.canonicalize()?;
        ensure!(
            actual.starts_with(&s.path)
                && actual.symlink_metadata()?.is_file()
                && !path.symlink_metadata()?.is_symlink(),
            "来源路径已变化，请重新盘点"
        );
        let size = actual.metadata()?.len();
        if size > m.bytes && size <= s.budget.bytes {
            return Ok(());
        }
        s.cursor.after = key.clone();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if size > s.budget.bytes {
            // Stale excerpts must not be offered when the current source is
            // over budget, even if another file also failed in the same pass.
            db.execute(
                "UPDATE items SET active=0 WHERE project=?1 AND source=?2",
                params![s.project, key],
            )?;
            let kind = parse::file_kind(&ext);
            let marker = format!("metadata:{}", sha(serde_json::to_vec(&(&key, size, kind))?));
            register(
                v,
                db,
                s,
                &key,
                Fragment {
                    attachment: Some((marker, size)),
                    ..Fragment::new(kind, "file_over_budget".into(), String::new())
                },
            )?;
            failure(s, "file_over_budget");
            s.cursor.part = 0;
            m.items -= 1;
            continue;
        }
        m.bytes -= size;
        let Ok(bytes) = file_bytes(&actual, size) else {
            failure(s, "file_unreadable");
            s.cursor.part = 0;
            m.items -= 1;
            continue;
        };
        let digest = sha(format!("{}:{}", s.repo, sha(&bytes)));
        if s.cursor.file_hash != digest {
            s.cursor.part = 0;
            s.cursor.file_hash = digest.clone();
        }
        let prior: Option<String> = db
            .query_row(
                "SELECT seen FROM file_cache WHERE project=?1 AND source=?2 AND digest=?3",
                params![s.project, key, digest],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(mark) = prior {
            db.execute(
                "UPDATE items SET seen=?1,active=1 WHERE project=?2 AND source=?3 AND seen=?4",
                params![s.cursor.seen, s.project, key, mark],
            )?;
            db.execute(
                "UPDATE file_cache SET seen=?1 WHERE project=?2 AND source=?3",
                params![s.cursor.seen, s.project, key],
            )?;
            retire_metadata(db, s, &key)?;
            s.cursor.unchanged += 1;
            s.cursor.part = 0;
            continue;
        }
        let parts = match parse::file(s, &ext, &bytes) {
            Ok(p) => p,
            Err(_) => {
                failure(s, "file_unreadable");
                s.cursor.part = 0;
                m.items -= 1;
                continue;
            }
        };
        retire_metadata(db, s, &key)?;
        if parts.is_empty() {
            m.items -= 1;
        }
        for part in parts.into_iter().skip(s.cursor.part) {
            if m.items == 0 || m.start.elapsed().as_secs() >= m.seconds {
                return Ok(());
            }
            register(v, db, s, &key, part)?;
            s.cursor.part += 1;
            m.items -= 1;
        }
        s.cursor.part = 0;
        db.execute(
            "INSERT INTO file_cache(project,source,digest,seen) VALUES(?1,?2,?3,?4)
            ON CONFLICT(project,source) DO UPDATE SET digest=excluded.digest,seen=excluded.seen",
            params![s.project, key, digest, s.cursor.seen],
        )?;
    }
    s.cursor.stage = 1;
    Ok(())
}

fn retire_metadata(db: &Connection, s: &Scope, key: &str) -> Result<()> {
    db.execute("UPDATE items SET active=0 WHERE project=?1 AND source=?2 AND fingerprint LIKE 'metadata:%' AND active=1",
        params![s.project,key])?;
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let marker = root
        .join(".git")
        .symlink_metadata()
        .context("请授权仓库根目录")?;
    ensure!(marker.is_dir() || marker.is_file(), "Git 仓库标记无效");
    let search = std::env::var_os("PATH").context("Git 不可用")?;
    let program = std::env::split_paths(&search)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(if cfg!(windows) { "git.exe" } else { "git" }))
        .find(|p| p.is_file() && p.canonicalize().is_ok_and(|file| !file.starts_with(root)))
        .context("Git 不可用")?;
    let mut cmd = Command::new(program);
    cmd.current_dir(root)
        .args([
            "--no-pager",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            "-c",
            if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            },
        ])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0");
    for k in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_EXTERNAL_DIFF",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        cmd.env_remove(k);
    }
    let out = cmd.output()?;
    ensure!(out.status.success(), "git history unavailable");
    Ok(String::from_utf8(out.stdout)?)
}
pub(super) fn branch_head(path: &Path, name: &str) -> Result<String> {
    ensure!(
        !name.is_empty()
            && name.len() <= 255
            && !name.starts_with('-')
            && !name.starts_with("refs/")
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')),
        "请指定本地短分支名"
    );
    let reference = format!("refs/heads/{name}");
    git(path, &["check-ref-format", &reference]).context("本地分支名无效")?;
    git(path, &["show-ref", "--hash", "--verify", &reference]).context("未找到指定的本地分支")
}
fn setup_git(s: &mut Scope) -> Result<()> {
    let root = git(&s.path, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        PathBuf::from(root.trim()).canonicalize()? == s.path,
        "请授权仓库根目录"
    );
    let head = if let Some(name) = &s.branch {
        branch_head(&s.path, name)?
    } else {
        git(&s.path, &["rev-parse", "--verify", "HEAD"])?
    };
    let head = head.trim();
    ensure!(
        (40..=64).contains(&head.len()) && head.bytes().all(|x| x.is_ascii_hexdigit()),
        "无效版本"
    );
    let roots = git(&s.path, &["rev-list", "--max-parents=0", head])?;
    let mut roots: Vec<_> = roots.lines().collect();
    roots.sort_unstable();
    s.repo = sha(roots.join(","));
    s.cursor.git_head = head.to_owned();
    Ok(())
}

#[derive(Serialize)]
struct Change {
    path: String,
    added: Option<u64>,
    removed: Option<u64>,
}

fn stats(
    s: &Scope,
    commit: &str,
    parents: &str,
    subject: &str,
) -> Result<(Vec<Change>, String, String, u64)> {
    let mut args = vec![
        "diff-tree",
        "--no-commit-id",
        "--numstat",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "-z",
        "-r",
    ];
    if let Some(parent) = parents.split_whitespace().next() {
        ensure!(
            (40..=64).contains(&parent.len()) && parent.bytes().all(|x| x.is_ascii_hexdigit()),
            "无效父提交"
        );
        args.push(parent);
    } else {
        args.push("--root");
    }
    args.extend([commit, "--"]);
    let raw = git(&s.path, &args)?;
    let rules = patterns(&s.exclude)?;
    let mut changes = vec![];
    let mut title = subject.to_owned();
    let mut new = 0u64;
    let mut old = 0u64;
    let mut binary = 0;
    for entry in raw.split_terminator('\0') {
        let mut fields = entry.splitn(3, '\t');
        let added = fields.next().context("git numstat")?.parse::<u64>().ok();
        let removed = fields.next().context("git numstat")?.parse::<u64>().ok();
        let path = Path::new(fields.next().context("git path")?);
        if !allowed(path, &rules)
            || !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            // Mixed commits can name an excluded file in the subject.
            title.clear();
            continue;
        }
        let path_text = path.to_string_lossy();
        let filename = path.file_name().context("git path")?.to_string_lossy();
        title = title
            .replace(path_text.as_ref(), "[file]")
            .replace(filename.as_ref(), "[file]");
        if added.is_none() {
            binary += 1;
        }
        new += added.unwrap_or_default();
        old += removed.unwrap_or_default();
        changes.push(Change {
            path: path_text.into_owned(),
            added,
            removed,
        });
    }
    let summary = format!("{} files +{new} -{old} ({binary} binary)", changes.len());
    let locator = format!("commit {} {summary}", &commit[..12]);
    Ok((
        changes,
        locator,
        format!("{summary}\n{title}"),
        raw.len() as u64,
    ))
}

fn scan_git(v: &Vault, db: &Connection, s: &mut Scope, m: &mut Meter) -> Result<()> {
    if !s.git || s.cursor.git_head.is_empty() {
        s.cursor.stage = 2;
        return Ok(());
    }
    if !m.available() {
        return Ok(());
    }
    let limit = m.items;
    let range = if s.cursor.git_base.is_empty() {
        s.cursor.git_head.clone()
    } else {
        format!("{}..{}", s.cursor.git_base, s.cursor.git_head)
    };
    let history = git(
        &s.path,
        &[
            "log",
            "--no-show-signature",
            "--no-ext-diff",
            "--no-textconv",
            "--no-notes",
            "--format=%H%x1f%cI%x1f%P%x1f%s",
            &format!("--skip={}", s.cursor.git_skip),
            &format!("--max-count={limit}"),
            &range,
            "--",
        ],
    )?;
    for line in history.lines() {
        if !m.available() {
            return Ok(());
        }
        if line.len() as u64 > m.bytes {
            if line.len() as u64 <= s.budget.bytes {
                return Ok(());
            }
            failure(s, "git_over_budget");
        } else {
            let mut fields = line.splitn(4, '\x1f');
            let commit = fields.next().context("git commit")?;
            ensure!(
                (40..=64).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit()),
                "git commit"
            );
            let observed = fields.next().context("git time")?;
            let parents = fields.next().context("git parents")?;
            let title = fields.next().context("git message")?;
            let mut f = Fragment::new("git", format!("commit {}", &commit[..12]), title.into());
            let mut changes = None;
            if s.branch.is_some() {
                let (files, locator, text, used) = stats(s, commit, parents, title)?;
                let needed = line.len() as u64 + used;
                if needed > m.bytes && needed <= s.budget.bytes {
                    return Ok(());
                }
                if files.is_empty() || needed > s.budget.bytes {
                    if needed > s.budget.bytes {
                        failure(s, "git_over_budget");
                    }
                    m.items -= 1;
                    s.cursor.git_skip += 1;
                    m.bytes = m.bytes.saturating_sub(needed);
                    continue;
                }
                m.bytes -= used;
                f.locator = locator;
                f.text = text;
                changes = Some(files);
            }
            f.observed = observed.into();
            f.commit = commit.into();
            f.event = commit.into();
            let id = register(v, db, s, commit, f)?;
            if let Some(files) = changes {
                db.execute(
                    "INSERT OR REPLACE INTO git_changes(candidate,files) VALUES (?1,?2)",
                    params![id, serde_json::to_string(&files)?],
                )?;
            }
            m.bytes -= line.len() as u64;
        }
        m.items -= 1;
        s.cursor.git_skip += 1;
    }
    if history.lines().count() < limit {
        s.cursor.stage = 2;
    }
    Ok(())
}

fn scan_codex(v: &Vault, db: &Connection, s: &mut Scope, m: &mut Meter) -> Result<()> {
    if !s.codex {
        s.cursor.stage = 3;
        return Ok(());
    }
    if !m.available() {
        return Ok(());
    }
    let mut client = codex::Client::start(&s.path, m.start, m.seconds)?;
    while m.available() {
        let prior = s.cursor.clone();
        match client.next(&s.path, &mut s.cursor)? {
            Some((source, f)) => {
                let size = f.text.len() as u64;
                if size > s.budget.bytes {
                    failure(s, "codex_over_budget");
                } else if size > m.bytes {
                    s.cursor = prior;
                    return Ok(());
                } else {
                    register(v, db, s, &source, f)?;
                    m.bytes -= size;
                }
                m.items -= 1;
            }
            None if s.cursor.stage == 3 => break,
            None => {}
        }
    }
    Ok(())
}

pub(super) fn scan(
    v: &Vault,
    db: &mut Connection,
    s: &mut Scope,
    limit: Option<usize>,
) -> Result<()> {
    ensure!(
        s.path.canonicalize()? == s.path && s.path.is_dir(),
        "目录变更，请重新授权"
    );
    ensure!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE project=? AND status='running')",
            [&s.project],
            |r| r.get::<_, bool>(0)
        )?,
        "项目有正在处理的批次"
    );
    let mut m = Meter {
        start: Instant::now(),
        items: limit.unwrap_or(s.budget.items).min(s.budget.items),
        bytes: s.budget.bytes,
        seconds: s.budget.seconds,
    };
    let tx = db.transaction()?;
    if s.cursor.stage == 3 || s.cursor.seen.is_empty() {
        let previous = std::mem::take(&mut s.cursor);
        s.cursor = Cursor {
            seen: Uuid::new_v4().to_string(),
            // An explicitly selected local branch may have no history in
            // common with the checkout. Never mix checkout files into it.
            stage: u8::from(s.branch.is_some()),
            ..Default::default()
        };
        if s.git {
            if setup_git(s).is_err() {
                failure(s, "git_unavailable");
            } else if previous.stage == 3
                && previous.failures == 0
                && (40..=64).contains(&previous.git_head.len())
                && previous.git_head.bytes().all(|c| c.is_ascii_hexdigit())
                && git(
                    &s.path,
                    &[
                        "merge-base",
                        "--is-ancestor",
                        &previous.git_head,
                        &s.cursor.git_head,
                    ],
                )
                .is_ok()
            {
                s.cursor.git_base = previous.git_head;
                tx.execute(
                    "UPDATE items SET seen=?1 WHERE project=?2 AND kind='git' AND active=1",
                    params![s.cursor.seen, s.project],
                )?;
            }
        }
    }
    if s.cursor.stage == 0 {
        scan_files(v, &tx, s, &mut m)?;
    }
    if s.cursor.stage == 1 && scan_git(v, &tx, s, &mut m).is_err() {
        failure(s, "git_unavailable");
        s.cursor.stage = 2;
    }
    if s.cursor.stage == 2 && scan_codex(v, &tx, s, &mut m).is_err() {
        failure(s, "codex_unavailable");
        s.cursor.stage = 3;
    }
    if s.cursor.stage == 3 && s.cursor.failures == 0 {
        tx.execute(
            "UPDATE items SET active=0 WHERE project=?1 AND seen<>?2 AND status!='done'",
            params![s.project, s.cursor.seen],
        )?;
    }
    s.last_scan = now();
    s.save(&tx)?;
    tx.commit()?;
    Ok(())
}
