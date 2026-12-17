use crate::{ApiError, ApiResult, AppState, Auth, accounts::audit, harness, ok};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;
use zhifu_core::sensitive;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/team/submissions", get(mine).post(submit))
        .route("/team/submissions/{id}/withdraw", post(withdraw))
        .route("/team/entries", get(entries))
        .route("/team/entries/{id}", get(detail))
        .route("/team/sources/{id}", get(source))
        .route("/team/ask", post(ask))
}

// Only short publication, retraction and rollback transactions hold this lock.
// Readers use PostgreSQL snapshots. Network and model calls never run under it.
pub async fn lock_publication(conn: &mut PgConnection) -> Result<(), ApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock(1290051)")
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    title: String,
    source: String,
    body: String,
    client_id: Option<String>,
    corrects: Option<Uuid>,
}

pub fn safe_text(text: &str, limit: usize) -> bool {
    if text.trim().is_empty() || text.len() > limit || text.contains('\0') || sensitive(text) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    !["zhifu://", "file://", "](../", "](./"]
        .iter()
        .any(|s| lower.contains(s))
}

async fn submit(State(s): State<AppState>, auth: Auth, Json(body): Json<Submission>) -> ApiResult {
    if !safe_text(&body.title, 1024)
        || !safe_text(&body.source, 4096)
        || !safe_text(&body.body, 128 * 1024)
    {
        return Err(ApiError::bad("标题、来源或正文为空、过长或包含敏感信息"));
    }
    let key = body.client_id.unwrap_or_else(|| {
        let content = json!([body.title, body.source, body.body, body.corrects]);
        format!("sha256:{}", zhifu_core::sha(content.to_string()))
    });
    if key.trim().is_empty() || key.len() > 256 || key.contains('\0') {
        return Err(ApiError::bad("幂等标识无效"));
    }
    let id = Uuid::new_v4();
    let mut tx = s.pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO submissions(id,user_id,title,source,body,client_id,corrects)
        VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(user_id,client_id) DO NOTHING",
    )
    .bind(id)
    .bind(auth.id)
    .bind(&body.title)
    .bind(&body.source)
    .bind(&body.body)
    .bind(&key)
    .bind(body.corrects)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 1 {
        if let Some(target) = body.corrects {
            sqlx::query("SELECT entry_id FROM current_entries WHERE entry_id=$1")
                .bind(target)
                .fetch_one(&mut *tx)
                .await?;
        }
        audit(&mut tx, &auth.username, "submission.create", id).await?;
    }
    let result:Option<Value>=sqlx::query_scalar(
        "SELECT to_jsonb(i)-'user_id'-'username' FROM submission_info i JOIN submissions s ON s.id=i.id
         WHERE s.user_id=$1 AND s.client_id=$2 AND s.title=$3 AND s.source=$4 AND s.body=$5
         AND s.corrects IS NOT DISTINCT FROM $6")
        .bind(auth.id).bind(&key).bind(&body.title).bind(&body.source).bind(&body.body).bind(body.corrects)
        .fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(result.ok_or_else(|| {
        ApiError::conflict("同一幂等标识已用于不同投稿")
    })?))
}

async fn mine(State(s): State<AppState>, auth: Auth) -> ApiResult {
    let result:Vec<Value>=sqlx::query_scalar(
        "SELECT to_jsonb(i)-'user_id'-'username' FROM submission_info i WHERE user_id=$1 ORDER BY updated_at DESC")
        .bind(auth.id).fetch_all(&s.pool).await?;
    Ok(Json(Value::Array(result)))
}

async fn withdraw(State(s): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    let mut tx = s.pool.begin().await?;
    lock_publication(&mut tx).await?;
    let changed = sqlx::query(
        "UPDATE submissions SET status='withdrawn',updated_at=now(),lease=NULL,error=NULL
        WHERE id=$1 AND (user_id=$2 OR $3) AND status<>'withdrawn'",
    )
    .bind(id)
    .bind(auth.id)
    .bind(auth.role == "admin")
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::not_found("找不到可撤回的投稿"));
    }
    // Only corrections whose evidence has disappeared lose their published state.
    // Keep independent earlier revisions and prevent an orphaned correction from
    // silently re-publishing text based on a withdrawn source.
    sqlx::query(
        "UPDATE submissions s SET status='cancelled',lease=NULL,updated_at=now(),
            error='关联来源已撤回，需重新核实'
        WHERE s.corrects IN (SELECT entry_id FROM revisions WHERE $1=ANY(source_ids))
        AND s.status IN ('queued','running','retrying','published')
        AND (NOT EXISTS(SELECT 1 FROM current_entries e WHERE e.entry_id=s.corrects)
             OR (s.status='published' AND NOT EXISTS(
                    SELECT 1 FROM visible_revisions r
                    WHERE r.entry_id=s.corrects AND s.id=ANY(r.source_ids)
                )))",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    audit(&mut tx, &auth.username, "submission.withdraw", id).await?;
    tx.commit().await?;
    Ok(ok())
}

async fn source(State(s): State<AppState>, _auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    let result: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title,'source',source,
        'body',body,'created_at',created_at) FROM submissions WHERE id=$1 AND status<>'withdrawn'
        AND EXISTS(SELECT 1 FROM visible_revisions r WHERE $1=ANY(r.source_ids))",
    )
    .bind(id)
    .fetch_one(&s.pool)
    .await?;
    Ok(Json(result))
}

pub fn search_terms(q: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for word in q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        let chars: Vec<_> = word.chars().take(64).collect();
        if !terms.contains(&word) {
            terms.push(word)
        }
        if chars.iter().any(|c| ('\u{3400}'..='\u{9fff}').contains(c)) {
            for pair in chars.windows(2) {
                let term = pair.iter().collect();
                if !terms.contains(&term) {
                    terms.push(term)
                }
            }
        }
        if terms.len() >= 32 {
            break;
        }
    }
    terms.truncate(32);
    if terms.is_empty() && !q.trim().is_empty() {
        terms.push(q.trim().to_lowercase())
    }
    terms
}

#[derive(Deserialize)]
struct Search {
    q: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

pub async fn search(
    pool: &PgPool,
    q: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<Value>, ApiError> {
    if q.len() > 4096 || q.contains('\0') {
        return Err(ApiError::bad("检索词过长或包含无效字符"));
    }
    let rows=sqlx::query_scalar(
        "WITH ranked AS (
             SELECT e.entry_id,e.revision,e.updated_at,
                 (SELECT coalesce(sum(
                    CASE WHEN strpos(lower(e.title),t)>0 THEN 4
                         WHEN strpos(lower(array_to_string(e.tags,' ')),t)>0 THEN 3
                         WHEN strpos(lower(e.body),t)>0 THEN 1 ELSE 0 END),0)
                    FROM unnest($1::text[]) t) score
             FROM current_entries e
         )
         SELECT to_jsonb(p) FROM ranked r JOIN entry_payload p ON p.id=r.entry_id AND p.revision=r.revision
         WHERE cardinality($1)=0 OR r.score>0
         ORDER BY r.score DESC,r.updated_at DESC,r.entry_id LIMIT $2 OFFSET $3")
        .bind(search_terms(q)).bind(limit).bind(offset).fetch_all(pool).await?;
    Ok(rows)
}

async fn entries(State(s): State<AppState>, _auth: Auth, Query(q): Query<Search>) -> ApiResult {
    Ok(Json(Value::Array(
        search(
            &s.pool,
            &q.q.unwrap_or_default(),
            i64::from(q.limit.unwrap_or(100).clamp(1, 100)),
            i64::from(q.offset.unwrap_or(0)),
        )
        .await?,
    )))
}

async fn detail(State(s): State<AppState>, _auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    let history: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(p) FROM entry_payload p WHERE id=$1 ORDER BY revision DESC",
    )
    .bind(id)
    .fetch_all(&s.pool)
    .await?;
    let mut item = history
        .first()
        .cloned()
        .ok_or_else(|| ApiError::not_found("条目不存在或来源已撤回"))?;
    item["history"] = Value::Array(history);
    Ok(Json(item))
}

#[derive(Clone, Debug, FromRow, Serialize)]
pub struct Revision {
    pub entry_id: Uuid,
    pub revision: i32,
    pub title: String,
    pub body: String,
    pub status: String,
    pub tags: Vec<String>,
    #[serde(skip)]
    pub source_ids: Vec<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    question: String,
}

fn citations(rows: &[Value], query: &str) -> Vec<Value> {
    let terms = search_terms(query);
    rows.iter()
        .map(|r| {
            let body = r["body"].as_str().unwrap_or_default();
            let lower = body.to_lowercase();
            let offset = terms
                .iter()
                .filter_map(|t| lower.find(t))
                .min()
                .unwrap_or(0);
            let start = lower[..offset].chars().count().saturating_sub(150);
            let excerpt = body.chars().skip(start).take(1200).collect::<String>();
            json!({"id":r["id"],"title":r["title"],"revision":r["revision"],"excerpt":excerpt})
        })
        .collect()
}

async fn ask(State(s): State<AppState>, auth: Auth, Json(q): Json<Question>) -> ApiResult {
    if !safe_text(&q.question, 4096) {
        return Err(ApiError::bad("问题为空、过长或包含敏感信息"));
    }
    let rows = search(&s.pool, &q.question, 6, 0).await?;
    let evidence = citations(&rows, &q.question);
    if evidence.is_empty() {
        return Ok(Json(
            json!({"answer":"没有找到已发布的相关证据。","citations":[],"fallback":true}),
        ));
    }
    let reply = harness::answer(&s, &q.question, &evidence).await;
    let mut tx = s.pool.begin().await?;
    let active: bool = sqlx::query_scalar("SELECT NOT disabled FROM users WHERE id=$1")
        .bind(auth.id)
        .fetch_one(&mut *tx)
        .await?;
    if !active {
        return Err(ApiError::forbidden("用户已停用"));
    }
    // The API may have spent seconds answering. Never return stale or retracted context.
    let valid: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (
        SELECT 1 FROM jsonb_to_recordset($1) c(id uuid,revision int)
        LEFT JOIN current_entries e ON e.entry_id=c.id AND e.revision=c.revision
        WHERE e.entry_id IS NULL)",
    )
    .bind(json!(evidence))
    .fetch_one(&mut *tx)
    .await?;
    if !valid {
        return Err(ApiError::conflict("检索期间证据发生变化，请重新提问"));
    }
    let result = match reply {
        Ok((answer, selected)) => json!({"answer":answer,"citations":selected,"fallback":false}),
        Err(reason) => {
            eprintln!("Team query returned evidence only ({reason:?})");
            json!({"answer":"问答暂不可用，以下为已发布条目的相关原文。","citations":evidence,"fallback":true})
        }
    };
    audit(
        &mut tx,
        &auth.username,
        if result["fallback"] == true {
            "ask.fallback"
        } else {
            "ask.answer"
        },
        "team",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(result))
}
