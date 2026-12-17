use super::*;
use std::{collections::BTreeSet, time::Instant};
use uuid::Uuid;
use zhifu_core::{Link, Record};

fn excerpt(v: &Vault, id: &str) -> Result<String> {
    ensure!(valid_hash(id), "候选标识无效");
    let p = directory(v, "evidence")?.join(format!("{id}.txt"));
    ensure!(p.symlink_metadata()?.is_file(), "证据片段无效");
    Ok(parse::scrub(&fs::read_to_string(p)?))
}

fn estimate(text: &str) -> u64 {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    (ascii.div_ceil(3) + text.chars().count() - ascii) as u64
}

pub(super) fn claim(
    v: &Vault,
    db: &Connection,
    p: &str,
    host: &str,
    limit: Option<usize>,
    chars: Option<usize>,
    deep: bool,
) -> Result<Value> {
    let mut s = scope(db, p)?;
    s.active()?;
    check_host(host)?;
    ensure!(host == s.host, "此宿主未获节选授权");
    ensure!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE project=? AND status='running')",
            [p],
            |r| r.get::<_, bool>(0)
        )?,
        "已有进行中的批次，请先提交或暂停"
    );
    let limit = limit.unwrap_or(s.budget.items).min(s.budget.items);
    let chars = chars
        .unwrap_or(if deep { 8192 } else { 1200 })
        .min(if deep { 8192 } else { 2400 });
    ensure!(limit > 0 && chars > 0, "批量和节选长度必须大于零");
    let start = Instant::now();
    let mut select=db.prepare("SELECT id,kind,locator,record FROM items
        WHERE active=1 AND project=?1 AND chars>0 AND selected>=0 AND
         ((?2=0 AND status='pending') OR (?2=1 AND status='done' AND deep=0 AND (score>=60 OR selected=1)))
        ORDER BY selected DESC,score DESC,id LIMIT ?3")?;
    let mut rows = select.query(params![p, deep, limit])?;
    let mut items = vec![];
    let mut estimated = 0;
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        if start.elapsed().as_secs() >= s.budget.seconds {
            break;
        }
        let id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let locator: String = row.get(2)?;
        let previous: Option<String> = row.get(3)?;
        let text = excerpt(v, &id)?;
        let mut cut = String::new();
        let overhead = estimate(&format!("{id} {kind} {locator}")) + 48;
        let mut ascii = 0u64;
        let mut other = 0u64;
        for c in text.chars().take(chars) {
            if bytes + cut.len() as u64 + c.len_utf8() as u64 > s.budget.bytes {
                break;
            }
            if c.is_ascii() {
                ascii += 1;
            } else {
                other += 1;
            }
            if estimated + overhead + ascii.div_ceil(3) + other > s.budget.tokens {
                break;
            }
            cut.push(c);
        }
        if cut.trim().is_empty() {
            break;
        }
        let tokens = estimate(&cut) + overhead;
        estimated += tokens;
        bytes += cut.len() as u64;
        items.push(
            json!({"id":id,"title":format!("{kind} · {locator}"),"locator":locator,
            "kind":kind,"text":cut,"truncated":cut.len()<text.len(),"estimated_tokens":tokens,
            "previous":previous}),
        );
    }
    let mut batch = None;
    let expires = Utc::now().timestamp() + s.budget.seconds as i64;
    if !items.is_empty() {
        let key = Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO leases(id,project,expires,deep) VALUES(?1,?2,?3,?4)",
            params![key, p, expires, deep],
        )?;
        for item in &items {
            db.execute(
                "UPDATE items SET batch=?1,status='running' WHERE id=?2",
                params![key, item["id"].as_str()],
            )?;
        }
        batch = Some(key);
        s.estimated_tokens += estimated;
        s.save(db)?;
    }
    Ok(
        json!({"batch":batch,"project":p,"items":items,"deep":deep,"remote":s.remote,
        "bytes":bytes,"estimated_tokens":estimated,"actual_cost":null,"expires":expires}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    batch: String,
    items: Vec<Answer>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Answer {
    id: String,
    title: String,
    summary: String,
    kind: String,
    status: String,
    conditions: String,
    tags: Vec<String>,
    params: BTreeMap<String, String>,
    links: Vec<Link>,
    failed: bool,
    skip: bool,
}

fn paraphrased(source: &str, answer: &str) -> bool {
    let compact = |s: &str| s.split_whitespace().collect::<String>();
    let a = compact(source);
    let b = compact(answer);
    if a.is_empty() || b.is_empty() || a == b {
        return false;
    }
    if b.chars().count() >= 32 && a.contains(&b) {
        return false;
    }
    let chars: Vec<_> = b.chars().collect();
    !chars
        .windows(64)
        .step_by(16)
        .any(|w| a.contains(&w.iter().collect::<String>()))
}

pub(super) fn submit(v: &Vault, db: &Connection, raw: &str) -> Result<Value> {
    let sent: Submission =
        serde_json::from_str(raw).map_err(|_| anyhow::anyhow!("摘要 JSON 格式无效"))?;
    let hash = sha(serde_json::to_vec(&serde_json::from_str::<Value>(raw)?)?);
    let (project, deep, request, result): (String, bool, String, Option<String>) = db
        .query_row(
            "SELECT project,deep,request,result FROM leases WHERE id=?",
            [&sent.batch],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .context("未知批次")?;
    if let Some(result) = result {
        ensure!(hash == request, "已提交批次的内容不能改变");
        return Ok(serde_json::from_str(&result)?);
    }
    let s = scope(db, &project)?;
    s.active()?;
    let count: usize = db.query_row(
        "SELECT COUNT(*) FROM items WHERE batch=? AND status='running'",
        [&sent.batch],
        |r| r.get(0),
    )?;
    ensure!(
        count > 0 && sent.items.len() == count,
        "批次已结束或缺少条目，请逐项提交或标记失败"
    );
    let mut ids = BTreeSet::new();
    let mut entries = vec![];
    let mut response = vec![];
    for a in sent.items {
        ensure!(
            ids.insert(a.id.clone()) && valid_hash(&a.id),
            "重复或无效的候选标识"
        );
        let mut record = db
            .query_row(
                "SELECT fingerprint,origin,locator,observed,git_commit FROM items
             WHERE id=?1 AND batch=?2 AND project=?3 AND status='running'",
                params![a.id, sent.batch, project],
                |r| {
                    Ok(Record {
                        schema: 1,
                        project: project.clone(),
                        repo: s.repo.clone(),
                        fingerprint: r.get(0)?,
                        origin: r.get(1)?,
                        locator: r.get(2)?,
                        observed: r.get(3)?,
                        commit: r.get(4)?,
                        ..Default::default()
                    })
                },
            )
            .optional()?
            .context("候选不属于本批次")?;
        if a.failed || a.skip {
            let state = if a.failed { "failed" } else { "skipped" };
            db.execute(
                "UPDATE items SET status=?1,batch=NULL WHERE id=?2",
                params![state, a.id],
            )?;
            response.push(json!({"id":a.id,"status":state}));
            continue;
        }
        let text = excerpt(v, &a.id)?;
        ensure!(
            paraphrased(&text, &a.summary),
            "请提交自己的归纳，不能复写原文"
        );
        record.kind = if a.kind.is_empty() {
            "evidence".into()
        } else {
            a.kind
        };
        if record.kind == "experiment" {
            record.run = record.origin.clone();
        }
        record.title = a.title;
        record.summary = a.summary;
        record.status = if a.status.is_empty() {
            "待验证".into()
        } else {
            a.status
        };
        record.conditions = a.conditions;
        record.tags = a.tags;
        record.params = a.params;
        record.links = a.links;
        if deep {
            let previous: String =
                db.query_row("SELECT record FROM items WHERE id=?", [&a.id], |r| r.get(0))?;
            record.links.push(Link {
                rel: "refines".into(),
                target: previous,
            });
        }
        record.validate()?;
        let record_id = record.id();
        db.execute(
            "UPDATE items SET status='done',record=?1,deep=?2,batch=NULL WHERE id=?3",
            params![record_id, deep, a.id],
        )?;
        response.push(json!({"id":a.id,"status":"done","record":record_id}));
        entries.push(record);
    }
    // The local write is replayable. If a crash separates the Git commit and
    // the catalog commit, the same typed records resolve to exactly the same IDs.
    let created = v.append_records(entries)?;
    let result = json!({"batch":sent.batch,"created":created,"items":response});
    atomic(
        &directory(v, "imports")?.join(format!("{}.json", sent.batch)),
        serde_json::to_vec(&result)?,
    )?;
    db.execute(
        "UPDATE leases SET request=?1,result=?2 WHERE id=?3",
        params![hash, serde_json::to_string(&result)?, sent.batch],
    )?;
    Ok(result)
}
