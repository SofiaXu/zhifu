//! Private sync is opt-in and deliberately independent of public submissions.
pub(crate) mod auth;
mod objects;
mod reconcile;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use reqwest::{StatusCode, blocking::Client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use zhifu_core::{Note, Vault, atomic, sha, valid_id};

#[derive(Args)]
pub struct SyncArgs {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 登录可信知府服务，密码从隐藏提示或标准输入读取
    Login {
        #[arg(long)]
        server: String,
        #[arg(long)]
        username: String,
        #[arg(long)]
        password_stdin: bool,
    },
    /// 撤销令牌并删除本机凭据
    Logout,
    /// 查看本机的同步配置与进度
    Status,
    /// 双向同步指定项目或所有项目
    Run {
        #[arg(long)]
        project: Option<String>,
    },
    /// 设置单附件自动传输阈值，单位 MiB
    SetLimit {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        mib: u64,
    },
    /// 查看云端历史
    History {
        id: String,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// 历史修订另存为新笔记，不覆盖本地笔记
    Restore {
        id: String,
        #[arg(long)]
        revision: i64,
    },
    /// 将云端快照恢复到独立目录
    Recover {
        #[arg(long)]
        to: PathBuf,
    },
}

fn state_path(v: &Vault) -> PathBuf {
    v.root.join("state/sync-v1")
}

struct Api {
    http: Client,
    server: String,
    id: String,
}
impl Api {
    fn url(&self, path: &str) -> String {
        format!("{}/private/{path}", self.server)
    }
}

pub fn client(v: &Vault) -> Result<(Client, String)> {
    let api = auth::connect(v)?;
    Ok((api.http, api.server))
}

#[derive(Serialize, Deserialize)]
struct Limits {
    default_mib: u64,
    projects: BTreeMap<String, u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            default_mib: 64,
            projects: BTreeMap::new(),
        }
    }
}
impl Limits {
    fn load(v: &Vault) -> Result<Self> {
        let file = state_path(v).join("limits.json");
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    }
    fn bytes(&self, project: &str) -> u64 {
        self.projects
            .get(project)
            .copied()
            .unwrap_or(self.default_mib)
            .saturating_mul(1024 * 1024)
    }
}

pub fn run(v: &Vault, args: SyncArgs) -> Result<Value> {
    let result = dispatch(v, args);
    if result.as_ref().is_err_and(|e| e.is::<auth::AccessDenied>()) {
        auth::clear_team(v, true)?;
    }
    result
}

fn dispatch(v: &Vault, args: SyncArgs) -> Result<Value> {
    let mut limits = Limits::load(v)?;
    match args.command.unwrap_or(Command::Run { project: None }) {
        Command::Login {
            server,
            username,
            password_stdin,
        } => auth::login(v, &server, &username, password_stdin),
        Command::Logout => auth::logout(v),
        Command::Status => {
            let progress = Progress::read(v)?;
            Ok(json!({"session":auth::info(v)?,"limits":limits,
                "cursor":progress.as_ref().map(|s|s.cursor),
                "projects":progress.as_ref().map(|s|&s.projects),
                "tracked":progress.as_ref().map_or(0,|s|s.bases.len())}))
        }
        Command::SetLimit { project, mib } => {
            ensure!(mib <= (i64::MAX as u64) / (1024 * 1024), "阈值过大");
            if let Some(p) = project {
                limits.projects.insert(p, mib);
            } else {
                limits.default_mib = mib;
            }
            atomic(
                &state_path(v).join("limits.json"),
                serde_json::to_vec(&limits)?,
            )?;
            Ok(serde_json::to_value(limits)?)
        }
        Command::History { id, offset } => {
            ensure!(valid_id(&id), "笔记 ID 无效");
            let api = auth::connect(v)?;
            Progress::load(v, &api)?;
            auth::get_json(
                api.http
                    .get(api.url(&format!("notes/{id}/history?offset={offset}"))),
            )
        }
        Command::Run { project } => {
            synchronize(v, &auth::connect(v)?, &limits, project.as_deref(), false)
        }
        Command::Recover { to } => recover(v, &auth::connect(v)?, &to),
        Command::Restore { id, revision } => restore(v, &auth::connect(v)?, &limits, &id, revision),
    }
}

#[derive(Deserialize)]
struct Revision {
    revision: i64,
    note: Note,
}

#[derive(Deserialize)]
struct Delta {
    head: i64,
    cursor: i64,
    items: Vec<Revision>,
}

impl Api {
    fn version(&self, id: &str, rev: i64) -> Result<Note> {
        ensure!(valid_id(id) && rev > 0, "笔记 ID 或修订号无效");
        let item: Revision = auth::get_json(
            self.http
                .get(self.url(&format!("notes/{id}/history/{rev}"))),
        )?;
        ensure!(item.note.id == id && item.revision == rev, "修订号不匹配");
        item.note.validate()?;
        Ok(item.note)
    }

    fn delta(&self, after: i64, until: Option<i64>, limit: i64) -> Result<Delta> {
        let mut request = self
            .http
            .get(self.url("changes"))
            .query(&[("after", after), ("limit", limit)]);
        if let Some(head) = until {
            request = request.query(&[("until", head)]);
        }
        let page: Delta = auth::get_json(request)?;
        ensure!(
            until.is_none_or(|u| u == page.head)
                && page.cursor <= page.head
                && (page.cursor > after || page.cursor == after && after == page.head),
            "服务器返回了无效的同步游标"
        );
        let mut last = after;
        for item in &page.items {
            item.note.validate()?;
            ensure!(
                item.revision > last && item.revision <= page.cursor,
                "修订顺序无效"
            );
            last = item.revision;
        }
        ensure!(last == page.cursor, "同步页不完整");
        Ok(page)
    }
}

fn digest(note: &Note) -> Result<String> {
    // Capture IDs are deterministic. Two offline machines can independently
    // capture the same source at different times without creating a conflict.
    let mut comparable = note.clone();
    comparable.updated.clear();
    Ok(sha(serde_json::to_vec(&comparable)?))
}

#[derive(Serialize, Deserialize)]
struct Base {
    revision: i64,
    hash: String,
    immutable_collision: bool,
}

// Keep only a checksum and revision of each common ancestor on disk. The body
// is fetched from the owner's history only when both sides have changed it.
#[derive(Serialize, Deserialize)]
struct Progress {
    schema: u32,
    server: String,
    owner: String,
    cursor: i64,
    projects: BTreeMap<String, i64>,
    bases: BTreeMap<String, Base>,
    objects: BTreeSet<String>,
    recovering: Option<i64>,
}

impl Progress {
    fn read(v: &Vault) -> Result<Option<Self>> {
        let p = state_path(v).join("progress.json");
        if !p.try_exists()? {
            return Ok(None);
        }
        let state: Self = serde_json::from_slice(&fs::read(p)?)?;
        ensure!(state.schema == 1, "同步状态格式不支持");
        Ok(Some(state))
    }

    fn load(v: &Vault, api: &Api) -> Result<Self> {
        let state = Self::read(v)?.unwrap_or_else(|| Self {
            schema: 1,
            server: api.server.clone(),
            owner: api.id.clone(),
            cursor: 0,
            projects: BTreeMap::new(),
            bases: BTreeMap::new(),
            objects: BTreeSet::new(),
            recovering: None,
        });
        ensure!(
            state.server == api.server && state.owner == api.id,
            "这个知识库已绑定其他服务器或账号，请为新账号选择独立知识库"
        );
        Ok(state)
    }

    fn save(&self, v: &Vault) -> Result<()> {
        atomic(
            &state_path(v).join("progress.json"),
            serde_json::to_vec(self)?,
        )
    }

    fn watermark(&self, project: Option<&str>) -> i64 {
        self.cursor.max(
            project
                .and_then(|p| self.projects.get(p).copied())
                .unwrap_or(0),
        )
    }

    fn advance(&mut self, project: Option<&str>, cursor: i64) {
        if let Some(project) = project {
            self.projects.insert(project.to_owned(), cursor);
        } else {
            self.cursor = cursor;
        }
    }
}

#[derive(Serialize, Default)]
struct Report {
    cursor: i64,
    pulled: usize,
    pushed: usize,
    merged: usize,
    conflicts: Vec<String>,
    transfers: objects::Transfers,
}

fn pull(
    v: &Vault,
    api: &Api,
    state: &mut Progress,
    project: Option<&str>,
    report: &mut Report,
) -> Result<()> {
    let mut until = state.recovering;
    let mut local: BTreeMap<_, _> = v.all()?.into_iter().map(|n| (n.id.clone(), n)).collect();
    loop {
        let page = api.delta(state.watermark(project), until, 20)?;
        // The very first remote commit may be replayed after process death.
        // Bind its owner first so the recovered files cannot accidentally be
        // pushed to another account before this page's cursor was saved.
        if !state_path(v).join("progress.json").try_exists()? {
            state.save(v)?;
        }
        until = Some(page.head);
        let mut batch = Vec::new();
        for remote in page.items {
            let note = remote.note;
            let existing = local.get(&note.id);
            if let Some(p) = project
                && p != note.project
                && existing.is_none_or(|n| n.project != p)
            {
                continue;
            }
            let base = state.bases.get(&note.id);
            if base.is_some_and(|b| remote.revision <= b.revision) {
                continue;
            }
            let changed = match (existing, base) {
                (Some(n), Some(b)) => digest(n)? != b.hash,
                (Some(_), None) => true,
                _ => false,
            };
            let resolution = reconcile::resolve(existing, &note, changed, || {
                let Some(b) = base else {
                    return Ok(None);
                };
                let old = api.version(&note.id, b.revision)?;
                ensure!(
                    digest(&old)? == b.hash,
                    "云端历史与本地基线不符，请先独立恢复核对"
                );
                Ok(Some(old))
            })?;
            report.pulled += usize::from(!resolution.writes.is_empty());
            report.merged += usize::from(resolution.merged);
            report.conflicts.extend(resolution.conflict);
            batch.extend(resolution.writes);
            state.bases.insert(
                note.id.clone(),
                Base {
                    revision: remote.revision,
                    hash: digest(&note)?,
                    immutable_collision: resolution.immutable_collision,
                },
            );
        }
        for note in &batch {
            local.insert(note.id.clone(), note.clone());
        }
        v.apply(batch, "Private sync: reconcile remote revisions")?;
        state.advance(project, page.cursor);
        // Advancing before the Git commit would skip writes after a crash.
        state.save(v)?;
        if page.cursor == page.head {
            return Ok(());
        }
    }
}

// false means another client won the compare-and-swap. Pull a new snapshot and
// reconcile it. Do not assign the cursor to an arbitrary POST result, which
// could conceal another device's intervening write.
fn push(
    api: &Api,
    state: &mut Progress,
    project: Option<&str>,
    notes: &[Note],
    report: &mut Report,
) -> Result<bool> {
    for note in notes {
        let hash = digest(note)?;
        let old = state.bases.get(&note.id);
        if old.is_some_and(|b| b.hash == hash || b.immutable_collision) {
            continue;
        }
        let base = old.map_or(0, |b| b.revision);
        let request = api
            .http
            .post(api.url("notes"))
            .json(&json!({"base":base,"note":note}));
        let (status, data) = auth::fetch(request)?;
        if status == StatusCode::CONFLICT {
            return Ok(false);
        }
        let ack: Revision = auth::response(status, &data)?;
        ensure!(
            ack.note == *note && ack.revision > base,
            "服务器未确认修订内容"
        );
        if state.watermark(project) + 1 == ack.revision {
            state.advance(project, ack.revision);
        }
        state.bases.insert(
            note.id.clone(),
            Base {
                revision: ack.revision,
                hash,
                immutable_collision: false,
            },
        );
        report.pushed += 1;
    }
    Ok(true)
}

fn synchronize(
    v: &Vault,
    api: &Api,
    limits: &Limits,
    project: Option<&str>,
    recovering: bool,
) -> Result<Value> {
    let mut state = Progress::load(v, api)?;
    ensure!(
        recovering == state.recovering.is_some(),
        "恢复任务未完成，请继续运行 sync recover"
    );
    let mut report = Report::default();
    for _ in 0..4 {
        pull(v, api, &mut state, project, &mut report)?;
        let notes: Vec<_> = v
            .all()?
            .into_iter()
            .filter(|n| project.is_none_or(|p| p == n.project))
            .collect();
        report.transfers.run(
            v,
            api,
            limits,
            notes.iter(),
            &mut state.objects,
            !recovering,
        )?;
        let result = if recovering {
            Ok(true)
        } else {
            push(api, &mut state, project, &notes, &mut report)
        };
        state.save(v)?;
        if result? {
            report.cursor = state.watermark(project);
            return Ok(serde_json::to_value(report)?);
        }
    }
    bail!("云端持续变更，已保留本机修改，请稍后重试")
}

fn restore(v: &Vault, api: &Api, limits: &Limits, id: &str, revision: i64) -> Result<Value> {
    let mut state = Progress::load(v, api)?;
    ensure!(state.recovering.is_none(), "请先完成正在进行的恢复任务");
    let old = api.version(id, revision)?;
    state.save(v)?;
    let mut copy = reconcile::fork(&old, "restored_from");
    copy.deleted = false;
    let mut transfers = objects::Transfers::default();
    transfers.run(
        v,
        api,
        limits,
        std::iter::once(&copy),
        &mut state.objects,
        false,
    )?;
    let new_id = copy.id.clone();
    state.save(v)?;
    v.apply(vec![copy], "Restore private historical revision")?;
    Ok(json!({"id":new_id,"from":id,"revision":revision,"transfers":transfers}))
}

fn recover(v: &Vault, api: &Api, target: &Path) -> Result<Value> {
    ensure!(!target.is_symlink(), "恢复目标不能是符号链接");
    let target = std::path::absolute(target)?;
    let existing = target
        .ancestors()
        .find(|p| p.exists())
        .context("找不到恢复目标的父目录")?;
    ensure!(
        !existing.canonicalize()?.starts_with(v.root.canonicalize()?),
        "恢复目录须位于当前库之外"
    );
    let dest = if !target.try_exists()? || fs::read_dir(&target)?.next().is_none() {
        let snapshot = api.delta(0, None, 1)?.head;
        let dest = Vault::init(target.clone())?;
        let mut state = Progress::load(&dest, api)?;
        state.recovering = Some(snapshot);
        state.save(&dest)?;
        dest
    } else {
        ensure!(
            target.join("state/sync-v1/progress.json").is_file(),
            "恢复目标必须为空"
        );
        let dest = Vault::open(target.clone())?;
        ensure!(
            Progress::load(&dest, api)?.recovering.is_some(),
            "不能覆盖已有知识库"
        );
        dest
    };
    // Explicit recovery asks for every available object, including items beyond
    // the automatic transfer limit. No credentials are copied into this vault.
    let all = Limits {
        default_mib: u64::MAX,
        projects: BTreeMap::new(),
    };
    let mut result = synchronize(&dest, api, &all, None, true)?;
    let mut state = Progress::load(&dest, api)?;
    state.recovering = None;
    state.save(&dest)?;
    result["to"] = json!(target);
    Ok(result)
}
