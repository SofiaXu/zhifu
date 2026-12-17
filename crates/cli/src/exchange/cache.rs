//! An online read always checks membership and refreshes the index. Only a
//! transport outage on the first request can use a still-valid opt-in copy.
use crate::sync::auth::{self, ExchangeAccess};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, time::Duration};
use zhifu_core::{Vault, atomic, valid_id};

#[derive(Serialize, Deserialize)]
struct Policy {
    schema: u32,
    session: String,
    hours: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    schema: u32,
    session: String,
    epoch: String,
    cursor: i64,
    issued: i64,
    expires: i64,
    hours: u32,
    entries: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct Change {
    id: String,
    revision: i64,
    entry: Option<Value>,
}
#[derive(Deserialize)]
struct Page {
    head: i64,
    cursor: i64,
    epoch: String,
    server_time: i64,
    expires_at: i64,
    offline_hours: u32,
    items: Vec<Change>,
}

pub(super) fn enable(v: &Vault, a: &ExchangeAccess, hours: u32) -> Result<()> {
    let p = Policy {
        schema: 1,
        session: a.session.clone(),
        hours,
    };
    atomic(&auth::policy_path(v), serde_json::to_vec(&p)?)?;
    if let Err(e) = refresh(v, a) {
        auth::clear_team(v, true)?;
        return Err(e);
    }
    Ok(())
}

fn stored(v: &Vault, a: Option<&ExchangeAccess>) -> Result<(u32, Option<Snapshot>)> {
    let policy = auth::policy_path(v);
    if a.is_none() || !policy.try_exists()? {
        auth::clear_team(v, true)?;
        return Ok((0, None));
    }
    let a = a.unwrap();
    let Ok(p) = serde_json::from_slice::<Policy>(&fs::read(policy)?) else {
        auth::clear_team(v, true)?;
        return Ok((0, None));
    };
    if p.schema != 1 || p.session != a.session || !(1..=168).contains(&p.hours) {
        auth::clear_team(v, true)?;
        return Ok((0, None));
    }
    let path = auth::cache_path(v);
    if !path.try_exists()? {
        return Ok((p.hours, None));
    }
    let loaded = auth::protect(&fs::read(path)?, false)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok());
    let now = Utc::now().timestamp();
    let valid = loaded.filter(|s| {
        s.schema == 1
            && s.session == a.session
            && valid_id(&s.epoch)
            && s.cursor >= 0
            && s.issued <= now
            && now < s.expires
            && (1..=p.hours).contains(&s.hours)
            && s.expires.saturating_sub(s.issued) <= i64::from(s.hours) * 3600
            && s.entries.iter().all(|(id, entry)| valid_entry(id, entry))
    });
    if valid.is_none() {
        auth::clear_team(v, false)?
    }
    Ok((p.hours, valid))
}

fn valid_entry(id: &str, v: &Value) -> bool {
    valid_id(id)
        && v["id"] == id
        && v["revision"].as_u64().is_some_and(|n| n > 0)
        && v["title"].is_string()
        && v["body"].is_string()
        && v["status"].is_string()
        && v["sources"].is_array()
        && v["tags"].is_array()
        && v["related"].is_array()
}

pub(super) fn status(v: &Vault, a: Option<&ExchangeAccess>) -> Result<Value> {
    let (hours, cache) = stored(v, a)?;
    Ok(
        json!({"requested_hours":hours,"effective_hours":cache.as_ref().map_or(0,|s|s.hours),
        "entries":cache.as_ref().map_or(0,|s|s.entries.len()),"expires_at":cache.map(|s|s.expires)}),
    )
}

pub(super) fn refresh(v: &Vault, a: &ExchangeAccess) -> Result<Vec<Value>> {
    let (hours, old) = stored(v, Some(a))?;
    let mut snapshot = old.unwrap_or_default();
    let mut first = true;
    let mut pinned = None;
    let mut restarts = 0;
    let issued = Utc::now().timestamp();
    let mut expiry = i64::MAX;
    let mut effective = hours;
    loop {
        let mut request = a
            .http
            .get(format!("{}/team/index", a.server))
            .timeout(Duration::from_secs(15))
            .query(&[("after", snapshot.cursor), ("limit", 50)]);
        if !snapshot.epoch.is_empty() {
            request = request.query(&[("epoch", &snapshot.epoch)])
        }
        if let Some(head) = pinned {
            request = request.query(&[("until", head)])
        }
        let result = request.send();
        if first
            && result
                .as_ref()
                .is_err_and(|e| e.is_connect() || e.is_timeout())
        {
            let now = Utc::now().timestamp();
            if snapshot.issued <= now && now < snapshot.expires {
                return Ok(snapshot.entries.into_values().collect());
            }
        }
        // A reply can indicate revocation or withdrawal. Do not resurrect an old
        // snapshot on a later network error or partially received refresh.
        if first {
            auth::clear_team(v, false)?;
            first = false;
        }
        let response = result
            .map_err(|e| e.without_url())
            .context("团队索引不可用，未使用过期缓存")?;
        let code = response.status();
        if matches!(code, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            auth::clear_team(v, true)?;
            return Err(auth::AccessDenied.into());
        }
        if code == StatusCode::CONFLICT && restarts < 2 {
            restarts += 1;
            pinned = None;
            snapshot = Snapshot::default();
            continue;
        }
        if !code.is_success() {
            bail!("团队索引更新失败，HTTP {code}")
        }
        let page: Page = response.json().context("团队索引响应无效")?;
        ensure!(
            valid_id(&page.epoch)
                && (snapshot.epoch.is_empty() || snapshot.epoch == page.epoch)
                && pinned.is_none_or(|h| h == page.head)
                && page.cursor <= page.head
                && (page.cursor > snapshot.cursor
                    || page.cursor == snapshot.cursor && page.cursor == page.head)
                && page.items.len() <= 50
                && page.offline_hours <= 168,
            "团队索引游标无效"
        );
        pinned = Some(page.head);
        snapshot.epoch = page.epoch;
        effective = effective.min(page.offline_hours);
        // Bound by the API's absolute expiry and by the remaining session
        // lifetime translated to the local clock. A rollback never extends it.
        let ttl = page
            .expires_at
            .saturating_sub(page.server_time)
            .clamp(0, i64::from(effective) * 3600);
        expiry = expiry.min(page.expires_at).min(issued + ttl);
        for item in page.items {
            ensure!(
                valid_id(&item.id)
                    && item.revision > snapshot.cursor
                    && item.revision <= page.cursor,
                "团队索引变更顺序无效"
            );
            snapshot.cursor = item.revision;
            match item.entry {
                Some(entry) => {
                    ensure!(valid_entry(&item.id, &entry), "团队索引条目无效");
                    snapshot.entries.insert(item.id, entry);
                }
                None => {
                    snapshot.entries.remove(&item.id);
                }
            }
        }
        ensure!(snapshot.cursor == page.cursor, "团队索引页不完整");
        if page.cursor == page.head {
            break;
        }
    }
    if effective > 0 && expiry > Utc::now().timestamp() {
        snapshot.schema = 1;
        snapshot.session = a.session.clone();
        snapshot.hours = effective;
        snapshot.issued = issued;
        snapshot.expires = expiry;
        let data = auth::protect(&serde_json::to_vec(&snapshot)?, true)?;
        atomic(&auth::cache_path(v), data)?;
    }
    Ok(snapshot.entries.into_values().collect())
}
