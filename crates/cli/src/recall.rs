//! Local fusion. Only index revisions and credentials go to the team API.
use super::*;
use std::collections::{BTreeSet, HashMap};

#[derive(clap::Args, Default)]
pub struct Recall {
    #[arg(default_value = "")]
    pub query: String,
    #[arg(long)]
    pub project: Option<String>,
    #[arg(long)]
    pub stage: Option<String>,
    #[arg(long)]
    pub task: Option<String>,
    #[arg(long)]
    pub tag: Option<String>,
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    #[arg(long)]
    pub local_only: bool,
}
fn tokens(s: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for part in s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|x| !x.is_empty())
    {
        if part.is_ascii() || part.chars().count() < 3 {
            set.insert(part.to_owned());
            continue;
        }
        let chars = part.chars().collect::<Vec<_>>();
        for pair in chars.windows(2) {
            set.insert(pair.iter().collect());
        }
    }
    set
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn contains_tag(i: &Value, tag: Option<&str>) -> bool {
    tag.is_none_or(|t| {
        i["tags"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == t))
    })
}
fn excerpt(body: &str, query: &str) -> String {
    let at = body.find(query).unwrap_or(0);
    let start = body[..at]
        .char_indices()
        .rev()
        .nth(40)
        .map(|p| p.0)
        .unwrap_or(0);
    body[start..].chars().take(240).collect()
}
pub fn run(v: &Vault, args: Recall) -> Result<Value> {
    let query = args.query.trim();
    ensure!(
        (1..=500).contains(&args.limit) && query.len() <= 4096,
        "invalid search limit or query"
    );
    let p = args.project.as_deref();
    let q = query.to_lowercase();
    let terms = tokens(&q);
    let mut docs = Vec::new();
    let mut failures = BTreeSet::new();
    let records = research::all(v)?;
    let graph = research::Graph::new(&records);
    for r in &records {
        if !research::visible(r, p, args.stage.as_deref(), args.task.as_deref()) {
            continue;
        }
        let id = r.id();
        if research::failed(r) {
            failures.insert(id.clone());
        }
        let mut doc = research::value(r);
        doc["space"] = json!("research");
        doc["body"] = json!(r.summary);
        doc["updated"] = json!(r.observed);
        doc["review"] = json!(graph.review.contains(&id));
        doc["superseded"] = json!(graph.displaced.contains(&id));
        docs.push(doc);
    }
    let fts = v
        .search(query, p, None, 500)?
        .into_iter()
        .enumerate()
        .map(|(i, x)| (text(&x["id"]).to_string(), i))
        .collect::<HashMap<_, _>>();
    for n in v.all()? {
        if n.deleted || p.is_some_and(|p| p != n.project) {
            continue;
        }
        let mut doc = json!(n);
        doc["space"] = json!("local");
        doc["review"] = json!(n.tags.iter().any(|t| t == "待复核"));
        docs.push(doc);
    }
    let mut team_error = None;
    if !args.local_only {
        match exchange::team_index(v) {
            Err(_) => team_error = Some("团队索引暂不可用，当前只检索本机内容。"),
            Ok(entries) => {
                for mut doc in entries {
                    if p.is_some_and(|p| doc["project"] != p && !contains_tag(&doc, Some(p))) {
                        continue;
                    }
                    doc["space"] = json!("team");
                    doc["kind"] = json!("knowledge");
                    doc["project"] = json!("团队");
                    doc["updated"] = doc["updated_at"].clone();
                    doc["links"] = json!(
                        doc["related"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|id| json!({"rel":"相关","target":id}))
                            .collect::<Vec<_>>()
                    );
                    docs.push(doc);
                }
            }
        }
    }
    docs.retain(|d| contains_tag(d, args.tag.as_deref()));
    let (scores, semantic) = match semantic::scores(v, query, &docs) {
        Ok(Some(scores)) => (scores, "enabled"),
        Ok(None) => (Vec::new(), "inactive"),
        Err(_) => (Vec::new(), "unavailable"),
    };
    let mut candidates = Vec::new();
    for (index, mut doc) in docs.into_iter().enumerate() {
        let title = text(&doc["title"]).to_lowercase();
        let body = text(&doc["body"]);
        let haystack = format!(
            "{} {} {} {} {} {} {} {} {} {} {}",
            title,
            body,
            doc["project"],
            doc["conditions"],
            doc["tags"],
            doc["aliases"],
            doc["params"],
            doc["status"],
            doc["run"],
            doc["locator"],
            doc["commit"]
        )
        .to_lowercase();
        let id = text(&doc["id"]);
        let rank = if doc["space"] == "local" {
            fts.get(id)
        } else {
            None
        };
        let hits = terms.iter().filter(|s| haystack.contains(*s)).count();
        let cos = scores.get(index).copied().unwrap_or_default();
        let exact = haystack.contains(&q);
        if !q.is_empty()
            && !exact
            && rank.is_none()
            && (hits == 0 || hits * 5 < terms.len())
            && cos < 0.78
        {
            continue;
        }
        let mut score = if q.is_empty() {
            0.0
        } else {
            (if title.contains(&q) {
                10.0
            } else if exact {
                5.0
            } else {
                0.0
            }) + 5.0 * (hits as f64) / (terms.len().max(1) as f64)
                + rank.map_or(0.0, |r| 3.0 / (1.0 + *r as f64 * 0.05))
                + (cos - 0.70).max(0.0) * 35.0
        };
        if doc["status"] == "已证明" || doc["status"] == "实验支持" {
            score += 1.0
        }
        if doc["review"] == true {
            score -= 1.5
        }
        if doc["superseded"] == true {
            score -= 3.0
        }
        if doc["kind"] == "memory" {
            score += 1.0
        }
        score += f64::from(graph.votes.get(id).copied().unwrap_or(0).clamp(-3, 3)) * 0.55;
        let excerpt = excerpt(body, query);
        doc["excerpt"] = json!(excerpt);
        doc["score"] = json!(score);
        if let Some(c) = scores.get(index) {
            doc["similarity"] = json!(c);
        }
        candidates.push((score, doc));
    }
    // Use a bounded two-hop bonus around matching titles. Do not surface new
    // documents by traversing out of a project or across a team boundary.
    if !q.is_empty() {
        let mut reached = BTreeSet::new();
        let mut adjacent: HashMap<String, Vec<String>> = HashMap::new();
        for (_, d) in &candidates {
            let space = text(&d["space"]);
            let id = format!("{space}/{}", text(&d["id"]));
            if text(&d["title"]).to_lowercase().contains(&q) {
                reached.insert(id.clone());
            }
            for link in d["links"].as_array().into_iter().flatten() {
                let target = format!("{space}/{}", text(&link["target"]));
                adjacent.entry(id.clone()).or_default().push(target.clone());
                adjacent.entry(target).or_default().push(id.clone());
            }
        }
        let mut frontier = reached.clone();
        for (distance, bonus) in [(1, 0.8), (2, 0.35)] {
            let next: BTreeSet<_> = frontier
                .iter()
                .flat_map(|s| adjacent.get(s).into_iter().flatten())
                .filter(|t| !reached.contains(*t) && adjacent.contains_key(*t))
                .cloned()
                .collect();
            if next.is_empty() {
                break;
            }
            for (score, d) in &mut candidates {
                if next.contains(&format!("{}/{}", text(&d["space"]), text(&d["id"]))) {
                    *score += bonus;
                    d["score"] = json!(*score);
                    d["distance"] = json!(distance);
                }
            }
            reached.extend(next.iter().cloned());
            frontier = next;
        }
    }
    candidates.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| text(&b.1["updated"]).cmp(text(&a.1["updated"])))
            .then_with(|| text(&a.1["id"]).cmp(text(&b.1["id"])))
    });
    let warnings = candidates
        .iter()
        .filter(|(_, x)| failures.contains(text(&x["id"])) || x["review"] == true)
        .take(6)
        .map(|(_, x)| {
            let status = if x["review"] == true {
                "待复核"
            } else {
                "相似失败"
            };
            format!(
                "{} · {} · {} [{}]",
                status,
                text(&x["title"]),
                text(&x["conditions"]),
                text(&x["id"])
            )
        })
        .collect::<Vec<_>>();
    let total = candidates.len();
    let items = candidates
        .into_iter()
        .take(args.limit)
        .map(|(_, x)| x)
        .collect::<Vec<_>>();
    Ok(
        json!({"items":items,"warnings":warnings,"total":total,"team_error":team_error,"semantic":semantic}),
    )
}
