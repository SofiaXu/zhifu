//! Only typed, size-limited research summaries and published team entries cross
//! these endpoints. Raw capture stores and private note content are never read.
use crate::{
    ApiError, ApiResult, AppState, Auth,
    accounts::{audit, bearer},
    private,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;
use zhifu_core::{Record, sha, valid_hash};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/private/records", get(records).post(append))
        .route("/team/index", get(team_index))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    project: String,
    record: Record,
}

async fn append(State(s): State<AppState>, auth: Auth, Json(req): Json<Submission>) -> ApiResult {
    let r = req.record;
    if r.project != req.project || r.validate().is_err() {
        return Err(ApiError::bad("摘要含敏感字段、格式不正确或不属于指定项目"));
    }
    let scope = sha(&r.project);
    let id = r.id();
    let mut tx = s.pool.begin().await?;
    let quota = private::lock_user(&mut tx, auth.id).await?;
    if let Some(rev) = sqlx::query_scalar::<_, i64>(
        "SELECT revision FROM private_records WHERE user_id=$1 AND record_id=$2 AND scope=$3",
    )
    .bind(auth.id)
    .bind(&id)
    .bind(&scope)
    .fetch_optional(&mut *tx)
    .await?
    {
        tx.commit().await?;
        return Ok(Json(json!({"id":id,"revision":rev,"created":false})));
    }
    let bytes = serde_json::to_vec(&r)
        .map_err(|_| ApiError::bad("摘要格式无效"))?
        .len() as i64;
    private::check_quota(&mut tx, auth.id, quota, bytes).await?;
    let rev:i64=sqlx::query_scalar("INSERT INTO private_records(user_id,scope,revision,record_id,record,bytes)
        VALUES($1,$2,(SELECT coalesce(max(revision),0)+1 FROM private_records WHERE user_id=$1 AND scope=$2),$3,$4,$5)
        RETURNING revision")
        .bind(auth.id).bind(&scope).bind(&id).bind(sqlx::types::Json(&r)).bind(bytes)
        .fetch_one(&mut *tx).await?;
    // The audit stream intentionally has no project, account, record id or text.
    audit(&mut tx, "member", "record.append", "private").await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id,"revision":rev,"created":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(default)]
    after: i64,
    until: Option<i64>,
    limit: Option<i64>,
    scope: Option<String>,
    project: Option<String>,
    epoch: Option<Uuid>,
}

async fn records(State(s): State<AppState>, auth: Auth, Query(q): Query<Request>) -> ApiResult {
    let scope = match (q.scope, q.project) {
        (Some(v), None) if valid_hash(&v) => v,
        (None, Some(name))
            if !name.trim().is_empty()
                && name.len() <= 180
                && !name.contains(['/', '\\', '\0']) =>
        {
            sha(name)
        }
        _ => return Err(ApiError::bad("必须指定单个项目范围")),
    };
    let latest: i64 = sqlx::query_scalar(
        "SELECT coalesce(max(revision),0) FROM private_records WHERE user_id=$1 AND scope=$2",
    )
    .bind(auth.id)
    .bind(&scope)
    .fetch_one(&s.pool)
    .await?;
    let head = q.until.unwrap_or(latest);
    if q.after < 0 || q.after > head || head > latest || q.epoch.is_some() {
        return Err(ApiError::conflict("摘要游标与此项目历史不一致"));
    }
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('revision',revision,'id',record_id,'record',record)
        FROM private_records WHERE user_id=$1 AND scope=$2 AND revision>$3 AND revision<=$4
        ORDER BY revision LIMIT $5",
    )
    .bind(auth.id)
    .bind(scope)
    .bind(q.after)
    .bind(head)
    .bind(q.limit.unwrap_or(20).clamp(1, 100))
    .fetch_all(&s.pool)
    .await?;
    let cursor = items
        .last()
        .and_then(|r| r["revision"].as_i64())
        .unwrap_or(q.after);
    Ok(Json(json!({"head":head,"cursor":cursor,"items":items})))
}

async fn team_index(
    State(s): State<AppState>,
    auth: Auth,
    headers: HeaderMap,
    Query(q): Query<Request>,
) -> ApiResult {
    if q.scope.is_some() || q.project.is_some() {
        return Err(ApiError::bad("团队索引不接收项目或查询内容"));
    }
    let mut tx = s.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    // Limit any offline grant to the earlier of session expiry and team policy.
    let (epoch,head,hours,server_time,expires_at):(Uuid,i64,i32,i64,i64)=sqlx::query_as(
        "SELECT c.epoch,c.head,p.offline_hours,
            floor(extract(epoch FROM now()))::bigint,
            floor(extract(epoch FROM least(t.expires_at,now()+p.offline_hours*interval '1 hour')))::bigint
        FROM team_index_clock c CROSS JOIN settings p
        CROSS JOIN sessions t JOIN users u ON t.user_id=u.id
        WHERE t.user_id=$1 AND t.token_hash=$2 AND NOT u.disabled AND t.expires_at>now()")
        .bind(auth.id).bind(bearer(&headers)?).fetch_optional(&mut *tx).await?
        .ok_or_else(||ApiError::new(StatusCode::UNAUTHORIZED,"令牌已失效"))?;
    if q.after < 0
        || q.after > head
        || q.epoch.is_some_and(|e| e != epoch)
        || q.until.is_some_and(|h| h != head)
    {
        return Err(ApiError::conflict("团队索引已变化，请重新拉取"));
    }
    let items:Vec<Value>=sqlx::query_scalar(
        "WITH changed AS (SELECT entry_id,cursor FROM team_index_changes WHERE cursor>$1 ORDER BY cursor LIMIT $2)
         SELECT jsonb_build_object('revision',c.cursor,'id',c.entry_id,'entry',to_jsonb(p))
         FROM changed c LEFT JOIN current_entries h ON h.entry_id=c.entry_id
         LEFT JOIN entry_payload p ON p.id=h.entry_id AND p.revision=h.revision
         ORDER BY c.cursor")
        .bind(q.after).bind(q.limit.unwrap_or(50).clamp(1,100)).fetch_all(&mut *tx).await?;
    let cursor = items
        .last()
        .and_then(|r| r["revision"].as_i64())
        .unwrap_or(q.after);
    tx.commit().await?;
    Ok(Json(
        json!({"epoch":epoch,"head":head,"cursor":cursor,"items":items,
        "offline_hours":hours,"server_time":server_time,"expires_at":expires_at}),
    ))
}
