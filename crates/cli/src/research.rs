//! Immutable history and reproducible projections. This module never enumerates raw evidence.
use super::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use zhifu_core::{Link, Record, sha, valid_hash};

#[derive(Subcommand)]
pub enum ResearchCmd {
    /// Submit a research statement on stdin, linking evidence by its record IDs
    Add {
        #[arg(long)]
        dry_run: bool,
    },
    Show {
        id: String,
    },
    #[command(alias = "reconstruct", alias = "consolidate")]
    Overview {
        #[arg(long)]
        project: Option<String>,
    },
    Feedback {
        id: String,
        #[arg(value_parser=["adopted","failed","improved","inapplicable"])]
        result: String,
    },
    /// Produce a bounded, private handoff with evidence references
    Handoff {
        #[arg(long)]
        project: String,
        #[arg(long, default_value_t = 12)]
        limit: usize,
        #[arg(long)]
        stage: Option<String>,
        #[arg(long)]
        task: Option<String>,
    },
}
pub fn all(v: &Vault) -> Result<Vec<Record>> {
    v.records()
}
pub fn save(v: &Vault, r: Record) -> Result<Value> {
    let id = r.id();
    let created = v.append_records(vec![r])? != 0;
    Ok(json!({"id":id,"created":created}))
}
pub fn value(r: &Record) -> Value {
    let mut val = json!(r);
    val["id"] = json!(r.id());
    val
}
pub fn failed(r: &Record) -> bool {
    matches!(
        r.status.as_str(),
        "失败" | "失败计算" | "未通过" | "failed" | "error" | "已否定" | "反例"
    ) && r.kind != "feedback"
}
fn contradict(rel: &str) -> bool {
    matches!(
        rel,
        "反驳" | "推翻" | "替代" | "纠正" | "更正" | "撤回" | "refutes" | "supersedes"
    )
}
fn dependent(rel: &str) -> bool {
    matches!(
        rel,
        "来源"
            | "依赖"
            | "依据"
            | "改进"
            | "复用"
            | "复现"
            | "支持"
            | "source"
            | "depends"
            | "uses"
    )
}
fn stamp(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|x| x.timestamp_millis())
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| {
                d.and_time(chrono::NaiveTime::MIN)
                    .and_utc()
                    .timestamp_millis()
            })
        })
        .unwrap_or(i64::MIN)
}

#[derive(Default)]
pub struct Graph {
    pub review: BTreeSet<String>,
    pub displaced: BTreeSet<String>,
    pub votes: BTreeMap<String, i32>,
    edges: BTreeSet<(String, String, String)>,
    missing: BTreeSet<String>,
    opportunities: Vec<String>,
}
impl Graph {
    fn edge(&mut self, a: &str, b: &str, r: &str) {
        if a != b {
            self.edges.insert((a.into(), b.into(), r.into()));
        }
    }
    pub fn new(rows: &[Record]) -> Self {
        let mut g = Self::default();
        let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut groups = BTreeMap::<(&str, String), String>::new();
        let mut events = BTreeMap::<String, (&Record, String)>::new();
        let ids: BTreeSet<_> = rows.iter().map(Record::id).collect();
        let mut queue = VecDeque::new();
        let mut sorted: Vec<_> = rows.iter().collect();
        sorted.sort_by_cached_key(|r| (stamp(&r.observed), r.id()));
        for r in sorted {
            let id = r.id();
            for l in &r.links {
                g.edge(&id, &l.target, &l.rel);
                if !ids.contains(&l.target) {
                    g.missing.insert(l.target.clone());
                }
                if dependent(&l.rel) {
                    deps.entry(l.target.clone()).or_default().push(id.clone());
                }
                if contradict(&l.rel) {
                    g.displaced.insert(l.target.clone());
                    queue.push_back(l.target.clone());
                }
                if r.kind == "feedback" && l.rel == "复用" {
                    *g.votes.entry(l.target.clone()).or_default() += match r.status.as_str() {
                        "adopted" | "improved" => 1,
                        "failed" | "inapplicable" => -1,
                        _ => 0,
                    };
                }
            }
            if matches!(r.status.as_str(), "已否定" | "过时" | "争议" | "待复核") {
                queue.push_back(id.clone());
            }
            // Anchor groups at one member to avoid quadratic edge growth. Grouping never
            // discards a record and never infers a shared run just from equal parameters.
            for (rel, key) in [
                ("同内容", r.fingerprint.clone()),
                ("同源", r.origin.clone()),
                ("同仓库", r.repo.clone()),
                (
                    "同一提交",
                    if r.commit.len() >= 40 {
                        r.commit.clone()
                    } else {
                        String::new()
                    },
                ),
            ] {
                if key.is_empty() {
                    continue;
                }
                let anchor = groups.entry((rel, key)).or_insert_with(|| id.clone());
                g.edge(&id, anchor, rel);
            }
            if !r.run.is_empty() && matches!(r.kind.as_str(), "experiment" | "verification") {
                let scope = if r.repo.is_empty() {
                    &r.project
                } else {
                    &r.repo
                };
                let key = sha(serde_json::to_vec(&(scope, &r.run)).unwrap());
                if let Some((old, other)) = events.get(&key) {
                    g.edge(&id, other, "同一运行候选");
                    if r.status != old.status
                        || r.params != old.params
                        || r.conditions != old.conditions
                    {
                        g.edge(&id, other, "争议");
                        queue.push_back(id.clone());
                        queue.push_back(other.clone());
                    }
                } else {
                    events.insert(key, (r, id.clone()));
                }
                if !r.params.is_empty() {
                    let key = sha(serde_json::to_vec(&(scope, &r.params, &r.conditions)).unwrap());
                    let anchor = groups.entry(("参数", key)).or_insert_with(|| id.clone());
                    g.edge(&id, anchor, "同条件");
                }
            }
            if matches!(r.kind.as_str(), "opportunity" | "route")
                || matches!(r.status.as_str(), "待验证" | "推测" | "争议")
                || failed(r)
            {
                let action = if failed(r) {
                    "改变条件后复验"
                } else if r.kind == "route" {
                    "继续探索"
                } else {
                    "补充验证"
                };
                g.opportunities
                    .push(format!("{} · {} [{}]", action, r.title, id));
            }
        }
        while let Some(id) = queue.pop_front() {
            if !g.review.insert(id.clone()) {
                continue;
            }
            if let Some(children) = deps.get(&id) {
                queue.extend(children.iter().cloned())
            }
        }
        g
    }
}
pub fn overview(v: &Vault, project: Option<&str>) -> Result<Value> {
    let mut rows = all(v)?;
    let g = Graph::new(&rows);
    rows.retain(|r| project.is_none_or(|p| p == r.project));
    rows.sort_by_cached_key(|r| (stamp(&r.observed), r.id()));
    let ids: BTreeSet<_> = rows.iter().map(Record::id).collect();
    let view = Graph::new(&rows);
    let review: Vec<_> = g.review.intersection(&ids).collect();
    let mut opportunities: Vec<_> = review
        .iter()
        .map(|id| format!("沿依赖复核 [{id}]"))
        .collect();
    opportunities.extend(view.opportunities);
    let edges: Vec<_> = view
        .edges
        .iter()
        .map(|(a, b, rel)| json!({"from":a,"to":b,"rel":rel}))
        .collect();
    let experiments = rows.iter().filter(|r| r.kind == "experiment").count();
    Ok(
        json!({"records":rows.iter().map(value).collect::<Vec<_>>(),"review":review,"superseded":g.displaced.intersection(&ids).collect::<Vec<_>>(),"missing":view.missing,"opportunities":opportunities,"edges":edges,"counts":{"records":rows.len(),"experiments":experiments,"failures":rows.iter().filter(|r|failed(r)).count()}}),
    )
}
fn bounded(s: &str) -> String {
    s.chars().take(420).collect()
}
pub fn handoff(
    v: &Vault,
    p: &str,
    limit: usize,
    stage: Option<&str>,
    task: Option<&str>,
) -> Result<Value> {
    ensure!((1..=50).contains(&limit), "limit must be 1..50");
    let all = all(v)?;
    let g = Graph::new(&all);
    let mut rows = all
        .iter()
        .filter(|r| r.project == p && visible(r, Some(p), stage, task))
        .collect::<Vec<_>>();
    rows.sort_by_cached_key(|r| std::cmp::Reverse((stamp(&r.observed), r.id())));
    let mut sections = BTreeMap::<&str, Vec<Value>>::new();
    for r in rows {
        let id = r.id();
        let k = if g.review.contains(&id) {
            "review"
        } else if failed(r) {
            "failures"
        } else {
            match r.kind.as_str() {
                "route" | "decision" => "goals",
                "memory" => "memory",
                "opportunity" => "next",
                "claim" | "paper" => "findings",
                _ => "progress",
            }
        };
        let list = sections.entry(k).or_default();
        if list.len() < limit {
            list.push(json!({"id":id,"title":r.title,"summary":bounded(&r.summary),"conditions":r.conditions,"status":r.status,"sources":r.links,"locator":r.locator}));
        }
    }
    Ok(
        json!({"schema":1,"scope":"private","project":p,"stage":stage,"task":task,"sections":sections}),
    )
}
pub fn visible(r: &Record, project: Option<&str>, stage: Option<&str>, task: Option<&str>) -> bool {
    if r.kind == "memory" {
        match r.params.get("level").map(String::as_str) {
            Some("personal") => return true,
            Some("stage")
                if stage.is_none() || r.params.get("stage").map(String::as_str) != stage =>
            {
                return false;
            }
            Some("task") if task.is_none() || r.params.get("task").map(String::as_str) != task => {
                return false;
            }
            _ => {}
        }
    }
    project.is_none_or(|p| p == r.project)
}
fn propose(v: &Vault, dry: bool) -> Result<Value> {
    let mut r = serde_json::from_str::<Record>(&input()?)?;
    if r.schema == 0 {
        r.schema = 1;
    }
    if r.status.is_empty() {
        r.status = "待验证".into();
    }
    if r.kind == "memory" {
        let level = r
            .params
            .get("level")
            .context("memory requires params.level")?;
        ensure!(
            matches!(level.as_str(), "personal" | "project" | "stage" | "task"),
            "invalid memory level"
        );
        if matches!(level.as_str(), "stage" | "task") {
            ensure!(
                r.params.get(level).is_some_and(|s| !s.is_empty()),
                "stage/task identifier required"
            );
        }
    }
    if matches!(
        r.kind.as_str(),
        "claim" | "paper" | "opportunity" | "decision" | "route" | "feedback" | "handoff"
    ) {
        ensure!(!r.links.is_empty(), "derived knowledge requires evidence");
    }
    let known = all(v)?;
    for l in &r.links {
        ensure!(known.iter().any(|x| x.id() == l.target), "unknown evidence");
    }
    if r.fingerprint.is_empty() {
        r.fingerprint = sha(r.summary.trim());
    }
    if r.origin.is_empty() {
        r.origin = sha(serde_json::to_vec(&(
            &r.project, &r.kind, &r.title, &r.run, &r.links,
        ))?);
    }
    if r.kind == "experiment" {
        ensure!(
            !r.run.trim().is_empty(),
            "independent runs need an explicit run ID"
        );
    }
    r.validate()?;
    if dry {
        return Ok(value(&r));
    }
    save(v, r)
}
pub fn run(v: &Vault, c: ResearchCmd) -> Result<Value> {
    match c {
        ResearchCmd::Add { dry_run } => propose(v, dry_run),
        ResearchCmd::Overview { project } => overview(v, project.as_deref()),
        ResearchCmd::Show { id } => {
            ensure!(valid_hash(&id), "invalid ID");
            Ok(value(
                &all(v)?
                    .into_iter()
                    .find(|r| r.id() == id)
                    .context("unknown record")?,
            ))
        }
        ResearchCmd::Handoff {
            project,
            limit,
            stage,
            task,
        } => handoff(v, &project, limit, stage.as_deref(), task.as_deref()),
        ResearchCmd::Feedback { id, result } => {
            let target = all(v)?
                .into_iter()
                .find(|r| r.id() == id)
                .context("unknown record")?;
            let text = input()?.trim().to_owned();
            let fp = sha(&text);
            save(
                v,
                Record {
                    schema: 1,
                    kind: "feedback".into(),
                    project: target.project,
                    title: format!("复用 · {}", target.title),
                    summary: text,
                    origin: sha(format!("{id}-{result}-{fp}")),
                    fingerprint: fp,
                    status: result,
                    links: vec![Link {
                        target: id,
                        rel: "复用".into(),
                    }],
                    ..Default::default()
                },
            )
        }
    }
}
