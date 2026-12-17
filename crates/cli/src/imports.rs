//! Private history catalog. No upstream upload or model client in this module.
mod batches;
mod codex;
mod discover;
mod parse;

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use zhifu_core::{Vault, atomic, now, sensitive, sha, valid_hash};

#[derive(clap::Subcommand)]
pub enum ImportCmd {
    /// Register one explicit historical source root. No host access by default.
    Allow {
        #[arg(long)]
        project: String,
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        git: bool,
        /// Inspect a named local branch with file statistics instead of the checkout.
        #[arg(long, requires = "git")]
        branch: Option<String>,
        #[arg(long)]
        codex: bool,
        #[arg(long)]
        host: Option<String>,
        #[arg(long, requires = "host")]
        remote: bool,
        #[arg(long)]
        exclude: Vec<String>,
        #[arg(long = "map")]
        fields: Vec<String>,
    },
    /// Change which user agent may receive bounded, filtered excerpts.
    Authorize {
        #[arg(long)]
        project: String,
        #[arg(long, conflicts_with = "off", required_unless_present = "off")]
        host: Option<String>,
        #[arg(long, requires = "host")]
        remote: bool,
        #[arg(long)]
        off: bool,
    },
    /// Discover metadata locally. Continue a prior incomplete pass.
    Discover {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        budget: Option<usize>,
    },
    Progress {
        #[arg(long)]
        project: Option<String>,
    },
    Preview {
        #[arg(long)]
        project: String,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Resolve a candidate, source or research record ID against this device.
    Locate {
        #[arg(long)]
        project: String,
        #[arg(long)]
        id: String,
        /// Show a private source location on the user's own terminal only.
        #[arg(long)]
        show_path: bool,
    },
    Select {
        #[arg(long)]
        project: String,
        #[arg(long = "id", required = true)]
        ids: Vec<String>,
        #[arg(long, conflicts_with = "exclude")]
        only: bool,
        #[arg(long)]
        exclude: bool,
    },
    Budget {
        #[arg(long)]
        project: String,
        #[arg(long)]
        items: Option<usize>,
        #[arg(long)]
        seconds: Option<u64>,
        #[arg(long)]
        bytes: Option<u64>,
        #[arg(long)]
        tokens: Option<u64>,
    },
    Batch {
        #[arg(long)]
        project: String,
        #[arg(long)]
        host: String,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        chars: Option<usize>,
        /// Revisit high-value first-pass summaries with a larger excerpt.
        #[arg(long)]
        deep: bool,
    },
    /// Read a batch of structured summaries from stdin.
    Submit,
    Pause {
        #[arg(long)]
        project: String,
    },
    Resume {
        #[arg(long)]
        project: String,
    },
    Retry {
        #[arg(long)]
        project: String,
    },
    Revoke {
        #[arg(long)]
        project: String,
    },
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Cursor {
    stage: u8,
    after: String,
    part: usize,
    file_hash: String,
    unchanged: usize,
    git_base: String,
    git_head: String,
    git_skip: usize,
    archived: bool,
    thread: Option<String>,
    turn: Option<String>,
    turn_number: usize,
    failures: usize,
    last_error: String,
    seen: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Budget {
    items: usize,
    seconds: u64,
    bytes: u64,
    tokens: u64,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            items: 20,
            seconds: 120,
            bytes: 16 * 1024 * 1024,
            tokens: 8192,
        }
    }
}
impl Budget {
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=1000).contains(&self.items)
                && (1..=86400).contains(&self.seconds)
                && (1..=268435456).contains(&self.bytes)
                && (1..=1000000).contains(&self.tokens),
            "预算超出范围"
        );
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Scope {
    project: String,
    path: PathBuf,
    git: bool,
    #[serde(default)]
    branch: Option<String>,
    codex: bool,
    host: String,
    remote: bool,
    exclude: Vec<String>,
    mapping: BTreeMap<String, String>,
    state: String,
    budget: Budget,
    cursor: Cursor,
    last_scan: String,
    estimated_tokens: u64,
    repo: String,
}
impl Scope {
    fn save(&self, db: &Connection) -> Result<()> {
        db.execute(
            "INSERT INTO sources(project,config) VALUES (?1,?2)
        ON CONFLICT(project) DO UPDATE SET config=excluded.config",
            params![self.project, serde_json::to_string(self)?],
        )?;
        Ok(())
    }
    fn active(&self) -> Result<()> {
        ensure!(self.state == "active", "来源已暂停或撤销");
        Ok(())
    }
}

fn directory(v: &Vault, name: &str) -> Result<PathBuf> {
    let local = v.root.join("local");
    for p in [&local, &local.join(name)] {
        fs::create_dir_all(p)?;
        ensure!(
            p.symlink_metadata()?.is_dir() && p.canonicalize()?.starts_with(v.root.canonicalize()?),
            "本地历史目录无效"
        );
    }
    Ok(local.join(name))
}

fn open(v: &Vault) -> Result<Connection> {
    let file = directory(v, "catalog")?.join("history.sqlite");
    ensure!(!file.is_symlink(), "本地清单不能是链接");
    let db = Connection::open(file)?;
    let version: u32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(version <= 1, "历史清单版本不兼容");
    if version == 0 {
        db.execute_batch(
            "
            BEGIN IMMEDIATE;
            CREATE TABLE sources(project TEXT PRIMARY KEY,config TEXT NOT NULL);
            CREATE TABLE items(
                id TEXT PRIMARY KEY, project TEXT NOT NULL, source TEXT NOT NULL,
                fingerprint TEXT NOT NULL, origin TEXT NOT NULL, kind TEXT NOT NULL,
                locator TEXT NOT NULL, observed TEXT NOT NULL, git_commit TEXT NOT NULL,
                bytes INTEGER NOT NULL, chars INTEGER NOT NULL, score INTEGER NOT NULL,
                status TEXT NOT NULL, selected INTEGER NOT NULL DEFAULT 0,
                batch TEXT, record TEXT, deep INTEGER NOT NULL DEFAULT 0,
                seen TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1
            );
            CREATE INDEX queue ON items(project,active,status,selected,score);
            CREATE INDEX provenance ON items(project,source);
            CREATE INDEX lease ON items(batch);
            CREATE TABLE leases(
                id TEXT PRIMARY KEY,project TEXT NOT NULL,expires INTEGER NOT NULL,
                deep INTEGER NOT NULL, request TEXT NOT NULL DEFAULT '', result TEXT
            );
            PRAGMA user_version=1;
            COMMIT;",
        )?;
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS file_cache (
        project TEXT NOT NULL,source TEXT NOT NULL,digest TEXT NOT NULL,seen TEXT NOT NULL,
        PRIMARY KEY(project,source))",
    )?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS git_changes(
        candidate TEXT PRIMARY KEY, files TEXT NOT NULL)",
    )?;
    Ok(db)
}

fn scope(db: &Connection, project: &str) -> Result<Scope> {
    let raw: String = db
        .query_row(
            "SELECT config FROM sources WHERE project=?",
            [project],
            |r| r.get(0),
        )
        .optional()?
        .context("项目尚未授权历史盘点")?;
    Ok(serde_json::from_str(&raw)?)
}

fn projects(db: &Connection, only: Option<&str>) -> Result<Vec<Scope>> {
    if let Some(p) = only {
        return Ok(vec![scope(db, p)?]);
    }
    let mut q = db.prepare("SELECT config FROM sources ORDER BY project")?;
    q.query_map([], |r| r.get::<_, String>(0))?
        .map(|s| Ok(serde_json::from_str(&s?)?))
        .collect()
}

fn counts(db: &Connection, only: Option<&str>) -> Result<Value> {
    let mut total = json!({"total":0,"pending":0,"running":0,"done":0,"failed":0,"skipped":0});
    let mut rows = vec![];
    for s in projects(db, only)? {
        let mut p = json!({"project":s.project,"state":s.state,"host":s.host,"remote":s.remote,
            "git":s.git,"branch_selected":s.branch.is_some(),"codex":s.codex,"budget":s.budget,"last_scan":s.last_scan,
            "scan_complete":s.cursor.stage==3,"scan_failures":s.cursor.failures,"unchanged_files":s.cursor.unchanged,
            "last_error":s.cursor.last_error,"estimated_tokens":s.estimated_tokens,
            "total":0,"pending":0,"running":0,"done":0,"failed":0,"skipped":0});
        let mut q = db.prepare(
            "SELECT status,count(*) FROM items WHERE project=? AND active=1 GROUP BY status",
        )?;
        let mut data = q.query([&s.project])?;
        while let Some(row) = data.next()? {
            let status: String = row.get(0)?;
            let n: u64 = row.get(1)?;
            p[&status] = json!(n);
            p["total"] = json!(p["total"].as_u64().unwrap() + n);
            for k in [&status[..], "total"] {
                total[k] = json!(total[k].as_u64().unwrap() + n);
            }
        }
        rows.push(p);
    }
    total["projects"] = json!(rows);
    Ok(total)
}

pub fn progress(v: &Vault) -> Result<Value> {
    let db = open(v)?;
    expire(&db)?;
    counts(&db, None)
}

fn expire(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE items SET status='failed',batch=NULL WHERE status='running' AND batch IN
        (SELECT id FROM leases WHERE expires<=?)",
        [Utc::now().timestamp()],
    )?;
    Ok(())
}

fn release(db: &Connection, project: &str) -> Result<()> {
    db.execute(
        "UPDATE items SET status=CASE WHEN record IS NULL THEN 'pending' ELSE 'done' END,
        batch=NULL WHERE project=? AND status='running'",
        [project],
    )?;
    Ok(())
}

fn check_host(h: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&h.len())
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            && !sensitive(h),
        "请使用短宿主标签"
    );
    Ok(())
}

fn preview(db: &Connection, p: &str, limit: usize, offset: usize) -> Result<Value> {
    let s = scope(db, p)?;
    ensure!(s.state != "revoked", "授权已撤销");
    let total: u64 = db.query_row(
        "SELECT count(*) FROM items WHERE project=? AND active=1",
        [p],
        |r| r.get(0),
    )?;
    let mut q=db.prepare("SELECT id,kind,locator,status,bytes,chars,fingerprint,score,selected,record,source
        FROM items WHERE project=?1 AND active=1 ORDER BY selected DESC,score DESC,id LIMIT ?2 OFFSET ?3")?;
    let mut rows = q.query(params![p, limit.clamp(1, 200), offset])?;
    let mut items = vec![];
    while let Some(r) = rows.next()? {
        let kind: String = r.get(1)?;
        let locator: String = r.get(2)?;
        let id: String = r.get(0)?;
        let fingerprint: String = r.get(6)?;
        let metadata_only = fingerprint.starts_with("metadata:");
        let label = if metadata_only {
            "超预算，仅元数据"
        } else {
            &locator
        };
        let mut item = json!({"id":id,"project":p,"kind":kind,"locator":locator,
            "title":format!("{kind} · {label} · {}",&id[..8]),
            "status":r.get::<_,String>(3)?,"bytes":r.get::<_,u64>(4)?,"chars":r.get::<_,u64>(5)?,
            "fingerprint":fingerprint,"metadata_only":metadata_only,"score":r.get::<_,i64>(7)?,
            "selected":r.get::<_,i64>(8)?,"record":r.get::<_,Option<String>>(9)?});
        if metadata_only {
            item["source_hash"] = json!(sha(r.get::<_, String>(10)?));
        }
        items.push(item);
    }
    Ok(json!({"total":total,"items":items}))
}

fn locate(v: &Vault, db: &Connection, p: &str, id: &str, show_path: bool) -> Result<Value> {
    ensure!(valid_hash(id), "来源标识无效");
    let scope = scope(db, p)?;
    scope.active()?;
    // A deeper analysis supersedes the primary catalog pointer. Prior immutable
    // records can still be located by their source event and content digest.
    let mut key = id.to_string();
    let direct: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM items WHERE active=1 AND project=?1
        AND (id=?2 OR origin=?2 OR record=?2))",
        params![p, id],
        |r| r.get(0),
    )?;
    if !direct
        && let Some(record) = v
            .records()?
            .into_iter()
            .find(|r| r.project == p && r.id() == id)
    {
        key = sha(format!("{}/{}", record.origin, record.fingerprint));
    }
    let mut query = db.prepare(
        "SELECT id,origin,fingerprint,kind,locator,source,record FROM items
        WHERE active=1 AND project=?1 AND (id=?2 OR origin=?2 OR record=?2) ORDER BY id",
    )?;
    let mut rows = query.query(params![p, key])?;
    let mut items = vec![];
    while let Some(row) = rows.next()? {
        let kind: String = row.get(3)?;
        let mut item = json!({"id":row.get::<_,String>(0)?,"origin":row.get::<_,String>(1)?,
            "fingerprint":row.get::<_,String>(2)?,"kind":kind,"locator":row.get::<_,String>(4)?,
            "record":row.get::<_,Option<String>>(6)?});
        if show_path {
            let source: String = row.get(5)?;
            if kind == "git" || kind == "codex" {
                item["path"] = json!(scope.path);
                item["source"] = json!(source);
                if kind == "git"
                    && let Some(branch) = &scope.branch
                {
                    let files: String = db.query_row(
                        "SELECT files FROM git_changes WHERE candidate=?",
                        [row.get::<_, String>(0)?],
                        |r| r.get(0),
                    )?;
                    item["changes"] = serde_json::from_str(&files)?;
                    item["branch"] = json!(branch);
                }
            } else {
                ensure!(
                    Path::new(&source)
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_))),
                    "目录定位无效"
                );
                item["path"] = json!(scope.path.join(source));
            }
        }
        items.push(item);
    }
    Ok(json!({"total":items.len(),"items":items}))
}

pub fn run(v: &Vault, c: ImportCmd) -> Result<Value> {
    use ImportCmd::*;
    if matches!(c, Progress { project: None }) {
        return progress(v);
    }
    let mut db = open(v)?;
    expire(&db)?;
    let tx = db.transaction()?;
    let project = match c {
        Allow {
            project,
            path,
            git,
            branch,
            codex,
            host,
            remote,
            exclude,
            fields,
        } => {
            ensure!(
                !project.trim().is_empty()
                    && project.len() <= 180
                    && !project.contains(['/', '\\', '\n', ':', '@'])
                    && !sensitive(&project),
                "请使用不含路径和账号的项目标签"
            );
            if let Some(h) = &host {
                check_host(h)?;
            }
            let path = path.canonicalize().context("目录不可用")?;
            let vault = v.root.canonicalize()?;
            ensure!(
                path.is_dir()
                    && path.parent().is_some()
                    && !path.starts_with(&vault)
                    && !vault.starts_with(&path),
                "授权目录必须独立于资料库"
            );
            ensure!(
                exclude.len() <= 64 && exclude.iter().all(|x| x.len() <= 256 && !x.is_empty()),
                "排除规则无效"
            );
            let mapping = parse::mapping(&fields)?;
            if let Some(name) = &branch {
                discover::branch_head(&path, name)?;
            }
            let mut s = Scope {
                project: project.clone(),
                path,
                git,
                branch,
                codex,
                host: host.unwrap_or_default(),
                remote,
                exclude,
                mapping,
                state: "active".into(),
                budget: Default::default(),
                cursor: Cursor::default(),
                last_scan: String::new(),
                estimated_tokens: 0,
                repo: String::new(),
            };
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sources WHERE project=?)",
                [&project],
                |r| r.get::<_, bool>(0),
            )? {
                let old = scope(&tx, &project)?;
                release(&tx, &project)?;
                if old.path == s.path
                    && old.exclude == s.exclude
                    && old.mapping == s.mapping
                    && old.git == git
                    && old.branch == s.branch
                    && old.codex == codex
                {
                    s.last_scan = old.last_scan;
                    s.cursor = old.cursor;
                    s.repo = old.repo;
                } else {
                    tx.execute("UPDATE items SET active=0 WHERE project=?", [&project])?;
                    tx.execute("DELETE FROM file_cache WHERE project=?", [&project])?;
                }
                s.budget = old.budget;
                s.estimated_tokens = old.estimated_tokens;
            }
            s.save(&tx)?;
            project
        }
        Discover { project, budget } => {
            ensure!(budget.is_none_or(|n| n > 0), "盘点预算必须大于零");
            tx.commit()?;
            for mut s in projects(&db, project.as_deref())? {
                if project.is_none() && s.state != "active" {
                    continue;
                }
                s.active()?;
                discover::scan(v, &mut db, &mut s, budget)?;
            }
            return counts(&db, project.as_deref());
        }
        Progress { project } => return counts(&tx, project.as_deref()),
        Preview {
            project,
            limit,
            offset,
        } => return preview(&tx, &project, limit, offset),
        Locate {
            project,
            id,
            show_path,
        } => return locate(v, &tx, &project, &id, show_path),
        Batch {
            project,
            host,
            limit,
            chars,
            deep,
        } => {
            let out = batches::claim(v, &tx, &project, &host, limit, chars, deep)?;
            tx.commit()?;
            return Ok(out);
        }
        Submit => {
            let out = batches::submit(v, &tx, &crate::input()?)?;
            tx.commit()?;
            return Ok(out);
        }
        Select {
            project,
            ids,
            exclude,
            only,
        } => {
            ensure!(scope(&tx, &project)?.state != "revoked", "授权已撤销");
            if only {
                tx.execute(
                    "UPDATE items SET selected=-1,status='skipped' WHERE project=? AND active=1
                    AND status IN ('pending','failed')",
                    [&project],
                )?;
            }
            for id in ids {
                ensure!(valid_hash(&id), "候选 ID 无效");
                ensure!(tx.execute("UPDATE items SET selected=?1,status=CASE WHEN ?1<0 THEN 'skipped' ELSE 'pending' END
                  WHERE project=?2 AND id=?3 AND active=1 AND chars>0 AND status IN ('pending','skipped','failed')",
                  params![if exclude{-1}else{1},project,id])?==1,"候选不可选择或已完成");
            }
            project
        }
        Budget {
            project,
            items,
            seconds,
            bytes,
            tokens,
        } => {
            let mut s = scope(&tx, &project)?;
            if let Some(x) = items {
                s.budget.items = x;
            }
            if let Some(x) = seconds {
                s.budget.seconds = x;
            }
            if let Some(x) = bytes {
                s.budget.bytes = x;
            }
            if let Some(x) = tokens {
                s.budget.tokens = x;
            }
            s.budget.validate()?;
            s.save(&tx)?;
            project
        }
        Authorize {
            project,
            host,
            remote,
            ..
        } => {
            let mut s = scope(&tx, &project)?;
            ensure!(s.state != "revoked", "请重新授权来源目录");
            release(&tx, &project)?;
            if let Some(h) = &host {
                check_host(h)?;
            }
            s.host = host.unwrap_or_default();
            s.remote = remote;
            s.save(&tx)?;
            project
        }
        Pause { ref project }
        | Resume { ref project }
        | Retry { ref project }
        | Revoke { ref project } => {
            let mut s = scope(&tx, project)?;
            ensure!(
                s.state != "revoked" || matches!(c, Revoke { .. }),
                "请重新授权来源目录"
            );
            match c {
                Pause { .. } => {
                    release(&tx, project)?;
                    s.state = "paused".into();
                }
                Resume { .. } => s.state = "active".into(),
                Revoke { .. } => {
                    release(&tx, project)?;
                    s.state = "revoked".into();
                    s.host.clear();
                    s.remote = false;
                }
                Retry { .. } => {
                    tx.execute("UPDATE items SET status=CASE WHEN record IS NULL THEN 'pending' ELSE 'done' END
                        WHERE project=? AND status='failed' AND active=1",[project])?;
                    if s.cursor.failures > 0 {
                        s.cursor = Cursor::default();
                    }
                }
                _ => unreachable!(),
            }
            s.save(&tx)?;
            project.clone()
        }
    };
    tx.commit()?;
    counts(&db, Some(&project))
}
