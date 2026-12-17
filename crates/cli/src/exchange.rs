//! Separate, per-project consent for immutable research summaries. This module
//! never reads a conversation, a source path, or the ordinary sync note map.
mod cache;

use crate::sync::auth::{self, ExchangeAccess};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};
use zhifu_core::{Record, Vault, atomic, sensitive, sha, valid_hash};

#[derive(Subcommand)]
pub enum ExchangeCmd {
    /// 查看当前账号的摘要授权、游标及团队索引缓存状态
    Status,
    /// 为当前库与已登录账号单独授权指定项目的脱敏研究摘要
    Allow {
        #[arg(long)]
        project: String,
    },
    /// 撤销本机的指定项目摘要授权，不删除历史
    Revoke {
        #[arg(long)]
        project: String,
    },
    /// 双向增量同步已授权的指定项目摘要
    Run {
        #[arg(long)]
        project: String,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// 显式允许当前会话离线缓存团队索引，0 关闭并清除缓存
    Cache {
        #[arg(long,value_parser=clap::value_parser!(u32).range(0..=168))]
        hours: u32,
    },
    /// 拉取当前获权的已发布团队条目，不向服务器发送本机查询
    Index,
}

#[derive(Default, Serialize, Deserialize)]
struct Checkpoint {
    cursor: i64,
    known: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
struct Consent {
    schema: u32,
    owner: String,
    projects: BTreeMap<String, Checkpoint>,
}

impl Consent {
    fn path(v: &Vault) -> PathBuf {
        v.root.join("state/exchange-v1/consent.json")
    }
    fn load(v: &Vault) -> Result<Self> {
        let path = Self::path(v);
        if !path.try_exists()? {
            return Ok(Self {
                schema: 1,
                owner: String::new(),
                projects: BTreeMap::new(),
            });
        }
        let stored: Self = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(
            stored.schema == 1 && valid_hash(&stored.owner),
            "摘要同步授权格式不支持"
        );
        Ok(stored)
    }
    fn save(&self, v: &Vault) -> Result<()> {
        atomic(Self::path(v).as_path(), serde_json::to_vec(self)?)
    }
    fn permits(&self, a: &ExchangeAccess) -> bool {
        a.compatible && (self.owner.is_empty() || self.owner == a.owner)
    }
}

fn access(v: &Vault) -> Result<ExchangeAccess> {
    auth::exchange_access(v)?.context("请先运行 zhifu sync login")
}

fn status(v: &Vault) -> Result<Value> {
    let a = auth::exchange_access(v)?;
    let c = Consent::load(v)?;
    let matches = a.as_ref().is_some_and(|a| c.permits(a));
    let projects: Vec<Value> = c
        .projects
        .iter()
        .filter(|_| matches)
        .map(|(project, p)| json!({"project":project,"cursor":p.cursor}))
        .collect();
    Ok(
        json!({"logged_in":a.is_some(),"account_matches":matches,"projects":projects,"cache":cache::status(v,a.as_ref())?}),
    )
}

pub fn run(v: &Vault, c: ExchangeCmd) -> Result<Value> {
    let result = dispatch(v, c);
    if result.as_ref().is_err_and(|e| e.is::<auth::AccessDenied>()) {
        auth::clear_team(v, true)?;
    }
    result
}

fn dispatch(v: &Vault, c: ExchangeCmd) -> Result<Value> {
    match c {
        ExchangeCmd::Status => status(v),
        ExchangeCmd::Allow { project } => {
            ensure!(
                !project.trim().is_empty()
                    && project.len() <= 180
                    && !project.contains(['\0', '/', '\\'])
                    && !sensitive(&project),
                "项目名无效"
            );
            let a = access(v)?;
            let mut cfg = Consent::load(v)?;
            ensure!(
                cfg.permits(&a),
                "当前库已绑定其他账号或实例，请使用独立资料库"
            );
            let me: Value = auth::get_json(a.http.get(format!("{}/me", a.server)))?;
            let id = me["id"].as_str().context("账号标识缺失")?;
            ensure!(
                sha(serde_json::to_vec(&(&a.server, id))?) == a.owner,
                "登录账号不匹配"
            );
            cfg.owner = a.owner;
            cfg.projects.entry(project).or_default();
            cfg.save(v)?;
            status(v)
        }
        ExchangeCmd::Revoke { project } => {
            let mut cfg = Consent::load(v)?;
            if cfg.projects.remove(&project).is_some() {
                cfg.save(v)?
            }
            status(v)
        }
        ExchangeCmd::Run { project, limit } => synchronize(v, &access(v)?, &project, limit),
        ExchangeCmd::Cache { hours } => {
            auth::clear_team(v, true)?;
            if hours > 0 {
                let a = access(v)?;
                cache::enable(v, &a, hours)?;
            }
            status(v)
        }
        ExchangeCmd::Index => Ok(Value::Array(team_index(v)?)),
    }
}

pub fn team_index(v: &Vault) -> Result<Vec<Value>> {
    let Some(a) = auth::exchange_access(v)? else {
        auth::clear_team(v, true)?;
        return Ok(vec![]);
    };
    cache::refresh(v, &a)
}

#[derive(Deserialize)]
struct Revision {
    revision: i64,
    id: String,
    record: Record,
}
#[derive(Deserialize)]
struct Page {
    cursor: i64,
    head: i64,
    items: Vec<Revision>,
}
#[derive(Deserialize)]
struct Ack {
    id: String,
    revision: i64,
    created: bool,
}

fn synchronize(v: &Vault, a: &ExchangeAccess, project: &str, limit: u32) -> Result<Value> {
    let mut cfg = Consent::load(v)?;
    ensure!(
        cfg.permits(a),
        "当前库已绑定其他账号或实例，请使用独立资料库"
    );
    ensure!(
        cfg.projects.contains_key(project),
        "须先单独授权此项目的脱敏摘要同步"
    );
    let url = format!("{}/private/records", a.server);
    let scope = sha(project);
    let mut head = None;
    let mut pulled = 0usize;
    let mut pushed = 0usize;
    loop {
        let after = cfg.projects[project].cursor;
        let mut req = a
            .http
            .get(&url)
            .query(&[("scope", &scope)])
            .query(&[("after", after), ("limit", i64::from(limit))]);
        if let Some(until) = head {
            req = req.query(&[("until", until)])
        }
        let page: Page = auth::get_json(req)?;
        ensure!(
            head.is_none_or(|h| h == page.head)
                && page.cursor <= page.head
                && ((page.cursor == after && after == page.head) || page.cursor > after)
                && page.items.len() == (page.cursor - after) as usize
                && page.items.len() <= limit as usize,
            "摘要分页游标异常"
        );
        head = Some(page.head);
        let mut batch = Vec::new();
        let checkpoint = cfg.projects.get_mut(project).unwrap();
        for row in page.items {
            row.record.validate().context("远端摘要校验失败")?;
            ensure!(
                row.revision == checkpoint.cursor + 1
                    && row.id == row.record.id()
                    && row.record.project == project,
                "摘要标识、顺序或项目不符"
            );
            checkpoint.cursor = row.revision;
            checkpoint.known.insert(row.id);
            batch.push(row.record);
        }
        // A crash before the checkpoint merely replays content-addressed records.
        if !batch.is_empty() {
            pulled += v.append_records(batch)?;
            cfg.save(v)?;
        }
        if page.cursor == page.head {
            break;
        }
    }
    for record in v.records()?.into_iter().filter(|r| r.project == project) {
        record.validate().context("本地摘要校验失败")?;
        let checkpoint = cfg.projects.get_mut(project).unwrap();
        let id = record.id();
        if checkpoint.known.contains(&id) {
            continue;
        }
        let ack: Ack = auth::get_json(
            a.http
                .post(&url)
                .json(&json!({"project":project,"record":record})),
        )?;
        ensure!(ack.id == id && ack.revision > 0, "云端未确认相同摘要");
        if ack.revision == checkpoint.cursor + 1 {
            checkpoint.cursor = ack.revision
        }
        checkpoint.known.insert(id);
        pushed += usize::from(ack.created);
        cfg.save(v)?;
    }
    Ok(
        json!({"project":project,"pushed":pushed,"pulled":pulled,"cursor":cfg.projects[project].cursor}),
    )
}
