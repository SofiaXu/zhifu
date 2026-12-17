use super::*;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
};
use zhifu_core::{Attachment, Link, hash_reader, sensitive, sha};

#[derive(clap::Args)]
pub struct Capture {
    #[arg(long)]
    title: String,
    #[arg(long, default_value = "")]
    project: String,
    #[arg(long)]
    file: Option<PathBuf>,
    #[arg(long)]
    attach: Vec<PathBuf>,
    /// Treat stdin as a binary attachment with this name
    #[arg(long, conflicts_with = "file")]
    binary: Option<String>,
    #[arg(long)]
    tag: Vec<String>,
    /// Unique run ID for independent experiments with identical output
    #[arg(long, default_value = "")]
    event: String,
}
pub fn capture(v: &Vault, a: Capture) -> Result<Value> {
    let mut attachments = vec![];
    for p in a.attach {
        let name = p.file_name().context("missing name")?.to_string_lossy();
        ensure!(!sensitive(&name), "sensitive attachment name");
        attachments.push(v.attach(&name, File::open(&p)?)?);
    }
    let body = if let Some(name) = a.binary {
        ensure!(!sensitive(&name), "sensitive attachment name");
        attachments.push(v.attach(&name, std::io::stdin().lock())?);
        a.title.clone()
    } else if let Some(p) = a.file {
        std::fs::read_to_string(p)?
    } else {
        input()?
    };
    ingest(v, &a.project, &a.title, &body, &a.event, a.tag, attachments)
}
fn stable(key: &str) -> String {
    let hash = sha(key);
    uuid::Uuid::parse_str(&hash[..32]).unwrap().to_string()
}
pub fn ingest(
    v: &Vault,
    project: &str,
    title: &str,
    body: &str,
    event: &str,
    tags: Vec<String>,
    attachments: Vec<Attachment>,
) -> Result<Value> {
    let body = body.replace("\r\n", "\n");
    let body = body.as_str();
    ensure!(
        !body.trim().is_empty() || !attachments.is_empty(),
        "empty material"
    );
    ensure!(
        !sensitive(&[project, title, body, event, &tags.join(" ")].join("\n")),
        "possible secret or private path, redact before capture"
    );
    let key = serde_json::to_string(&(project, title, body, event, &attachments))?;
    let mut src = Note::new("source", title, body);
    src.id = stable(&format!("source:{key}"));
    src.project = project.into();
    src.tags = tags.clone();
    if !event.is_empty() {
        src.aliases.push(event.into());
    }
    src.attachments = attachments;
    let mut item = Note::new("inbox", title, &body.chars().take(400).collect::<String>());
    item.project = project.into();
    item.tags = tags;
    item.id = stable(&format!("inbox:{key}"));
    item.links.push(Link {
        rel: "来源".into(),
        target: src.id.clone(),
    });
    let exists = v.get(&src.id).is_ok();
    let out = json!({"source":src.id,"inbox":item.id,"duplicate":exists});
    if !exists {
        v.apply(vec![src, item], "Capture evidence")?;
    }
    Ok(out)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    title: String,
    body: String,
    status: String,
    sources: Vec<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    links: Vec<Link>,
}
pub fn organize(v: &Vault, s: &str, dry: bool) -> Result<Value> {
    let p: Proposal = serde_json::from_str(s)?;
    ensure!(
        !p.sources.is_empty() && !p.body.trim().is_empty(),
        "evidence and body required"
    );
    ensure!(
        [
            "推测",
            "待验证",
            "实验支持",
            "已证明",
            "已否定",
            "过时",
            "争议"
        ]
        .contains(&p.status.as_str()),
        "unknown status"
    );
    ensure!(
        !sensitive(
            &[
                p.title.as_str(),
                p.body.as_str(),
                &p.aliases.join(" "),
                &p.tags.join(" ")
            ]
            .join("\n")
        ),
        "possible credentials or private path"
    );
    let mut note = if let Some(id) = &p.id {
        let n = v.get(id)?;
        ensure!(
            n.kind == "knowledge" && !n.deleted && p.base.as_deref() == Some(&n.updated),
            "stale revision or invalid target"
        );
        n
    } else {
        Note::new("knowledge", &p.title, &p.body)
    };
    let mut changes = vec![];
    let mut links = p.links;
    for l in &links {
        ensure!(
            matches!(
                l.rel.as_str(),
                "依赖" | "支持" | "反驳" | "改进" | "替代" | "相关"
            ),
            "put evidence IDs in sources, use documented relations in links"
        );
        ensure!(!v.get(&l.target)?.deleted, "link target is archived");
    }
    let mut ids = HashSet::new();
    let mut scope = p.id.as_ref().map(|_| note.project.clone());
    for id in &p.sources {
        let mut src = v.get(id)?;
        if src.kind == "inbox" {
            let evidence = src
                .links
                .iter()
                .find(|l| l.rel == "来源")
                .context("missing source")?
                .target
                .clone();
            ensure!(
                !src.deleted || p.id.is_some(),
                "inbox material already processed, use the source ID to split"
            );
            if !src.deleted {
                src.deleted = true;
                src.updated = now();
                changes.push(src);
            }
            src = v.get(&evidence)?;
        }
        ensure!(
            src.kind == "source" && !src.deleted,
            "expected source or pending inbox"
        );
        if scope.as_ref().is_some_and(|s| s != &src.project) {
            scope = Some("跨项目".into());
        } else {
            scope = Some(src.project.clone());
        }
        for a in src.attachments {
            if !note.attachments.contains(&a) {
                note.attachments.push(a);
            }
        }
        if ids.insert(src.id.clone()) {
            links.push(Link {
                rel: "来源".into(),
                target: src.id,
            });
        }
    }
    // Corrections preserve the full evidence chain, including negative results.
    for l in &note.links {
        if l.rel == "来源" && !links.contains(l) {
            links.push(l.clone());
        }
    }
    note.links = links;
    note.project = scope.unwrap_or_default();
    note.title = p.title;
    note.body = p.body;
    note.status = p.status;
    note.tags = p.tags;
    note.aliases = p.aliases;
    note.updated = now();
    if p.id.is_none() {
        note.id = stable(&serde_json::to_string(&(
            &note.title,
            &note.body,
            &note.links,
        ))?);
        if let Ok(old) = v.get(&note.id) {
            return Ok(json!({"duplicate":true,"note":old}));
        }
    }
    note.validate()?;
    let mut affected = vec![];
    if p.id.is_some() {
        let mut impacted = HashSet::from([note.id.clone()]);
        let all = v.all()?;
        loop {
            let before = impacted.len();
            for n in &all {
                if n.kind == "knowledge"
                    && !n.deleted
                    && !impacted.contains(&n.id)
                    && n.links.iter().any(|l| {
                        matches!(l.rel.as_str(), "依赖" | "改进" | "支持")
                            && impacted.contains(&l.target)
                    })
                {
                    impacted.insert(n.id.clone());
                    affected.push(n.id.clone());
                    if !n.tags.iter().any(|tag| tag == "待复核") {
                        let mut dep = n.clone();
                        dep.tags.push("待复核".into());
                        dep.updated = now();
                        changes.push(dep);
                    }
                }
            }
            if before == impacted.len() {
                break;
            }
        }
    }
    changes.push(note.clone());
    if !dry {
        v.apply(changes, "Organize evidence and flag dependent claims")?;
    }
    Ok(json!({"dry_run":dry,"note":note,"review":affected}))
}
pub fn maintain(v: &Vault, topics: bool) -> Result<Value> {
    let all = v.all()?;
    let active: Vec<_> = all.iter().filter(|n| !n.deleted).collect();
    let ids: HashSet<_> = active.iter().map(|n| &n.id).collect();
    let mut seen = HashSet::new();
    let mut failures = vec![];
    let mut review = vec![];
    let mut groups: BTreeMap<String, Vec<Link>> = BTreeMap::new();
    for n in &active {
        for a in &n.attachments {
            if seen.insert(&a.sha256) {
                let p = v.object(&a.sha256)?;
                if !p.is_file()
                    || p.metadata()?.len() != a.size
                    || hash_reader(File::open(&p)?)? != a.sha256
                {
                    failures.push(json!({"id":n.id,"missing_or_damaged":a.sha256}));
                }
            }
        }
        for l in &n.links {
            if !ids.contains(&l.target) {
                failures.push(json!({"id":n.id,"broken":l}));
            }
        }
        if n.kind != "knowledge" {
            continue;
        }
        if !n.links.iter().any(|l| l.rel == "来源") {
            failures.push(json!({"id":n.id,"issue":"no source"}))
        }
        if matches!(n.status.as_str(), "争议" | "过时" | "待验证")
            || n.tags.iter().any(|t| t == "待复核")
            || n.links.iter().any(|l| l.rel == "反驳")
        {
            review.push(&n.id);
        }
        for t in &n.tags {
            groups.entry(t.clone()).or_default().push(Link {
                rel: "相关".into(),
                target: n.id.clone(),
            });
        }
    }
    let mut updates = vec![];
    if topics {
        let mut generated = HashSet::new();
        for (tag, links) in groups {
            let mut t = Note::new("topic", &tag, "");
            t.id = stable(&format!("topic:{tag}"));
            generated.insert(t.id.clone());
            for l in &links {
                let k = v.get(&l.target)?;
                t.body += &format!(
                    "- [{}](../knowledge/{}.md) · {}\n",
                    k.title, l.target, k.status
                );
            }
            t.links = links;
            if v.get(&t.id)
                .is_ok_and(|old| !old.deleted && old.body == t.body && old.links == t.links)
            {
                continue;
            }
            updates.push(t);
        }
        for t in &active {
            if t.kind == "topic"
                && t.id == stable(&format!("topic:{}", t.title))
                && !generated.contains(&t.id)
            {
                let mut n = (*t).clone();
                n.deleted = true;
                n.updated = now();
                updates.push(n);
            }
        }
    }
    let changed = updates.len();
    v.apply(updates, "Refresh topic index")?;
    Ok(
        json!({"issues":failures,"review":review,"topics_changed":changed,"active":active.len(),"objects":seen.len()}),
    )
}
