use crate::{
    ApiError, ApiResult, AppState, Auth,
    accounts::{audit, token_pair, user_json},
    ok, team,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, patch, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/invites", post(invite))
        .route("/admin/users", get(users))
        .route("/admin/users/{id}", patch(change_user))
        .route("/admin/users/{id}/revoke", post(revoke))
        .route("/admin/jobs", get(jobs))
        .route("/admin/jobs/{id}/retry", post(retry))
        .route("/admin/jobs/{id}/cancel", post(cancel))
        .route("/admin/entries/{id}/rollback", post(rollback))
        .route("/admin/settings", get(settings).patch(change_settings))
        .route("/admin/stats", get(stats))
        .route("/admin/audit", get(events))
}

async fn users(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM users ORDER BY created_at")
        .fetch_all(&s.pool)
        .await?;
    let mut result = Vec::new();
    for id in ids {
        result.push(user_json(&s.pool, id).await?)
    }
    Ok(Json(Value::Array(result)))
}

async fn invite(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    let (invite, hash) = token_pair();
    let mut tx = s.pool.begin().await?;
    let expires_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO invitations(creator,token_hash) VALUES($1,$2) RETURNING expires_at",
    )
    .bind(auth.id)
    .bind(hash)
    .fetch_one(&mut *tx)
    .await?;
    audit(&mut tx, &auth.username, "invite.create", "member").await?;
    tx.commit().await?;
    Ok(Json(json!({"invite":invite,"expires_at":expires_at})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UserPatch {
    role: Option<String>,
    disabled: Option<bool>,
    quota_bytes: Option<i64>,
}

async fn change_user(
    State(s): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(p): Json<UserPatch>,
) -> ApiResult {
    auth.admin()?;
    if p.role
        .as_deref()
        .is_some_and(|v| !matches!(v, "admin" | "member"))
        || p.quota_bytes.is_some_and(|n| n < 0)
    {
        return Err(ApiError::bad("角色或配额无效"));
    }
    if id == auth.id && (p.role.as_deref() == Some("member") || p.disabled == Some(true)) {
        return Err(ApiError::forbidden("不能停用自己或移除自身管理员权限"));
    }
    let mut tx = s.pool.begin().await?;
    // Serialize changes that could otherwise let two admins remove each other.
    sqlx::query("SELECT pg_advisory_xact_lock(1290052)")
        .execute(&mut *tx)
        .await?;
    let still_admin: bool =
        sqlx::query_scalar("SELECT role='admin' AND NOT disabled FROM users WHERE id=$1")
            .bind(auth.id)
            .fetch_one(&mut *tx)
            .await?;
    if !still_admin {
        return Err(ApiError::forbidden("管理员权限已撤销"));
    }
    sqlx::query_scalar::<_, Uuid>(
        "UPDATE users SET role=coalesce($2,role),disabled=coalesce($3,disabled),
        quota_bytes=coalesce($4,quota_bytes) WHERE id=$1 RETURNING id",
    )
    .bind(id)
    .bind(&p.role)
    .bind(p.disabled)
    .bind(p.quota_bytes)
    .fetch_one(&mut *tx)
    .await?;
    if p.disabled == Some(true) || p.role.as_deref() == Some("member") {
        sqlx::query("DELETE FROM invitations WHERE creator=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if p.disabled == Some(true) || (p.role.is_some() && id != auth.id) {
        sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    audit(&mut tx, &auth.username, "account.update", id).await?;
    tx.commit().await?;
    Ok(Json(user_json(&s.pool, id).await?))
}

async fn revoke(State(s): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    auth.admin()?;
    let mut tx = s.pool.begin().await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &auth.username, "account.revoke", id).await?;
    tx.commit().await?;
    Ok(ok())
}

async fn jobs(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    let list: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(i)-'user_id' FROM submission_info i ORDER BY updated_at DESC",
    )
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(Value::Array(list)))
}

async fn retry(State(s): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    auth.admin()?;
    let mut tx = s.pool.begin().await?;
    let changed=sqlx::query("UPDATE submissions SET status='queued',ready_at=now(),updated_at=now(),
        lease=NULL,attempts=0,error=NULL WHERE id=$1 AND status IN ('failed','cancelled','published','retrying')
        AND (corrects IS NULL OR EXISTS(SELECT 1 FROM current_entries e WHERE e.entry_id=submissions.corrects))")
        .bind(id).execute(&mut *tx).await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::conflict("当前任务无法重试"));
    }
    audit(&mut tx, &auth.username, "job.retry", id).await?;
    tx.commit().await?;
    Ok(ok())
}

async fn cancel(State(s): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> ApiResult {
    auth.admin()?;
    let mut tx = s.pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE submissions SET status='cancelled',updated_at=now(),lease=NULL,error=NULL
        WHERE id=$1 AND status IN ('queued','running','retrying')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::conflict("当前任务无法取消"));
    }
    audit(&mut tx, &auth.username, "job.cancel", id).await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct Version {
    revision: i32,
}

async fn rollback(
    State(s): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(v): Json<Version>,
) -> ApiResult {
    auth.admin()?;
    let mut tx = s.pool.begin().await?;
    team::lock_publication(&mut tx).await?;
    let saved=sqlx::query("INSERT INTO revisions(entry_id,revision,title,body,status,tags,source_ids,related)
        SELECT entry_id,(SELECT max(revision)+1 FROM revisions WHERE entry_id=$1),title,body,status,tags,source_ids,related
        FROM visible_revisions WHERE entry_id=$1 AND revision=$2")
        .bind(id).bind(v.revision).execute(&mut *tx).await?;
    if saved.rows_affected() == 0 {
        return Err(ApiError::not_found("版本不存在或其来源已撤回"));
    }
    audit(
        &mut tx,
        &auth.username,
        "entry.rollback",
        format!("{}@{}", id, v.revision),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Clone, FromRow, Serialize)]
pub struct Settings {
    pub model: String,
    pub paused: bool,
    pub concurrency: i32,
    pub daily_tokens: i64,
    pub review_days: i32,
    pub offline_hours: i32,
}

impl Settings {
    fn response(self, s: &AppState) -> ApiResult {
        let mut v = json!(self);
        v["configured"] = json!(s.model.configured());
        Ok(Json(v))
    }
}

async fn settings(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    sqlx::query_as::<_, Settings>("SELECT * FROM settings")
        .fetch_one(&s.pool)
        .await?
        .response(&s)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPatch {
    model: Option<String>,
    paused: Option<bool>,
    concurrency: Option<i32>,
    daily_tokens: Option<i64>,
    review_days: Option<i32>,
    offline_hours: Option<i32>,
}

async fn change_settings(
    State(s): State<AppState>,
    auth: Auth,
    Json(p): Json<SettingsPatch>,
) -> ApiResult {
    auth.admin()?;
    if p.model
        .as_deref()
        .is_some_and(|v| !matches!(v, "deepseek-flash" | "deepseek-v4-pro"))
        || p.concurrency.is_some_and(|n| !(1..=8).contains(&n))
        || p.daily_tokens
            .is_some_and(|n| !(1000..=1000000000).contains(&n))
        || p.review_days.is_some_and(|n| !(0..=365).contains(&n))
        || p.offline_hours.is_some_and(|n| !(0..=168).contains(&n))
    {
        return Err(ApiError::bad(
            "模型名称、日预算、并发数、复核周期或离线缓存时限无效",
        ));
    }
    let mut tx = s.pool.begin().await?;
    let settings:Settings=sqlx::query_as("UPDATE settings SET model=coalesce($1,model),paused=coalesce($2,paused),
        concurrency=coalesce($3,concurrency),daily_tokens=coalesce($4,daily_tokens),review_days=coalesce($5,review_days),
        offline_hours=coalesce($6,offline_hours)
        RETURNING *")
        .bind(p.model).bind(p.paused).bind(p.concurrency).bind(p.daily_tokens).bind(p.review_days)
        .bind(p.offline_hours)
        .fetch_one(&mut *tx).await?;
    audit(&mut tx, &auth.username, "settings.update", "team").await?;
    tx.commit().await?;
    settings.response(&s)
}

async fn stats(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    let stats:Value=sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'db_ok',true,
            'users',(SELECT count(*) FROM users),
            'entries',(SELECT count(*) FROM current_entries),
            'queued',(SELECT count(*) FROM submissions WHERE status IN ('queued','retrying')),
            'running',(SELECT count(*) FROM submissions WHERE status='running'),
            'failed',(SELECT count(*) FROM submissions WHERE status='failed'),
            'tokens_today',(SELECT coalesce(sum(tokens),0) FROM model_calls WHERE created_at>=date_trunc('day',now(),'UTC')),
            'storage_bytes',pg_database_size(current_database()),
            'private_bytes',(SELECT coalesce(sum(bytes),0) FROM private_revisions)
                +(SELECT coalesce(sum(bytes),0) FROM private_records)+(SELECT coalesce(sum(size),0) FROM private_objects)
        )").fetch_one(&s.pool).await?;
    Ok(Json(stats))
}

async fn events(State(s): State<AppState>, auth: Auth) -> ApiResult {
    auth.admin()?;
    let events: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(a) FROM audit a ORDER BY created_at DESC LIMIT 300")
            .fetch_all(&s.pool)
            .await?;
    Ok(Json(Value::Array(events)))
}
