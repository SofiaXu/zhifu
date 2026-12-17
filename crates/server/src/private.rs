//! User-scoped snapshots and resumable objects. No public queue or model access.

use crate::{ApiError, AppState, Auth};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Utc};
use futures::{TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;
use zhifu_core::Note;

const CHUNK: i64 = 1024 * 1024;
type Tx<'a> = Transaction<'a, Postgres>;
type Page = Result<Json<Value>, ApiError>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/private/changes", get(changes))
        .route("/private/notes", get(list).post(write))
        .route("/private/notes/{id}", get(detail))
        .route("/private/notes/{id}/history", get(history))
        .route("/private/notes/{id}/history/{revision}", get(version))
        .route("/private/objects/{hash}/status", get(object_status))
        .route("/private/objects/{hash}", get(download).put(upload))
}

const USAGE: &str = "SELECT
        (SELECT COALESCE(sum(bytes), 0) FROM private_revisions WHERE user_id=$1)::bigint +
        (SELECT COALESCE(sum(bytes), 0) FROM private_records WHERE user_id=$1)::bigint +
        (SELECT COALESCE(sum(size), 0) FROM private_objects WHERE user_id=$1)::bigint";

pub async fn usage(pool: &PgPool, user_id: Uuid) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(USAGE)
        .bind(user_id)
        .fetch_one(pool)
        .await?)
}

// Quota checks and cursor advancement must share a transaction and owner lock.
pub(crate) async fn lock_user(tx: &mut Tx<'_>, user: Uuid) -> Result<i64, ApiError> {
    let quota =
        sqlx::query_scalar("SELECT quota_bytes FROM users WHERE id=$1 AND NOT disabled FOR UPDATE")
            .bind(user)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| ApiError::forbidden("账号不可用"))?;
    sqlx::query(
        "DELETE FROM private_objects WHERE user_id=$1 AND NOT complete
        AND touched < now() - interval '7 days'",
    )
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(quota)
}

pub(crate) async fn check_quota(
    tx: &mut Tx<'_>,
    user: Uuid,
    quota: i64,
    need: i64,
) -> Result<(), ApiError> {
    let used: i64 = sqlx::query_scalar(USAGE)
        .bind(user)
        .fetch_one(&mut **tx)
        .await?;
    if need > quota.saturating_sub(used) {
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "私人空间配额不足",
        ));
    }
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
struct Revision {
    revision: i64,
    created_at: DateTime<Utc>,
    #[sqlx(json)]
    note: Note,
}

#[derive(Deserialize)]
struct Edit {
    base: i64,
    note: Note,
}

async fn write(
    State(s): State<AppState>,
    auth: Auth,
    Json(edit): Json<Edit>,
) -> Result<Json<Revision>, ApiError> {
    let note = edit.note;
    note.validate().map_err(|_| ApiError::bad("笔记校验失败"))?;
    let id: Uuid = note.id.parse().map_err(|_| ApiError::bad("笔记 ID 无效"))?;
    if id.to_string() != note.id || edit.base < 0 {
        return Err(ApiError::bad("笔记 ID 或基础版本无效"));
    }
    let mut tx = s.pool.begin().await?;
    let quota = lock_user(&mut tx, auth.id).await?;
    let old = sqlx::query_as::<_, Revision>(
        "SELECT revision, created_at, note FROM private_revisions
        WHERE user_id=$1 AND note_id=$2 ORDER BY revision DESC LIMIT 1",
    )
    .bind(auth.id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(old) = old.as_ref() {
        if old.note == note {
            // A lost response must not consume quota a second time.
            tx.commit().await?;
            return Ok(Json(Revision {
                note,
                revision: old.revision,
                created_at: old.created_at,
            }));
        }
        if old.note.kind == "source" || note.kind != old.note.kind {
            return Err(ApiError::conflict("来源快照和记录类别固定，请另建记录"));
        }
    }
    if old.map_or(0, |r| r.revision) != edit.base {
        return Err(ApiError::conflict("版本已改变，请先拉取增量"));
    }
    let bytes = serde_json::to_vec(&note)
        .map_err(|_| ApiError::bad("笔记无效"))?
        .len() as i64;
    check_quota(&mut tx, auth.id, quota, bytes).await?;
    let saved = sqlx::query_as::<_, Revision>(
        "INSERT INTO private_revisions(user_id, revision, note_id, note, bytes)
         VALUES($1, (SELECT COALESCE(max(revision), 0)+1 FROM private_revisions WHERE user_id=$1),
                 $2, $3, $4) RETURNING revision, created_at, note",
    )
    .bind(auth.id)
    .bind(id)
    .bind(sqlx::types::Json(&note))
    .bind(bytes)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(saved))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Delta {
    after: i64,
    until: Option<i64>,
    limit: Option<i64>,
}

async fn changes(State(s): State<AppState>, auth: Auth, Query(q): Query<Delta>) -> Page {
    let latest: i64 = sqlx::query_scalar(
        "SELECT COALESCE(max(revision), 0) FROM private_revisions WHERE user_id=$1",
    )
    .bind(auth.id)
    .fetch_one(&s.pool)
    .await?;
    let head = q.until.unwrap_or(latest);
    if q.after < 0 || q.after > head || head > latest {
        return Err(ApiError::conflict(
            "游标超出当前库的历史范围，请恢复到新目录核对",
        ));
    }
    // Coalesce per-note updates within a fixed high water mark. A new write to
    // an earlier page is seen by the next run, never lost to pagination.
    let items = sqlx::query_as::<_, Revision>(
        "SELECT revision, created_at, note FROM private_revisions
         WHERE user_id=$1 AND revision IN (
             SELECT max(revision) FROM private_revisions
             WHERE user_id=$1 AND revision>$2 AND revision<=$3 GROUP BY note_id
         ) ORDER BY revision LIMIT $4",
    )
    .bind(auth.id)
    .bind(q.after)
    .bind(head)
    .bind(q.limit.unwrap_or(20).clamp(1, 50))
    .fetch_all(&s.pool)
    .await?;
    let cursor = items.last().map_or(head, |r| r.revision);
    Ok(Json(json!({"head":head,"cursor":cursor,"items":items})))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Filter {
    q: String,
    project: String,
    include_deleted: bool,
    limit: Option<i64>,
    offset: i64,
}

async fn list(State(s): State<AppState>, auth: Auth, Query(q): Query<Filter>) -> Page {
    let condition = "FROM (
        SELECT DISTINCT ON (note_id) revision, created_at, note
        FROM private_revisions WHERE user_id=$1 ORDER BY note_id, revision DESC
    ) AS latest
    WHERE ($2 OR NOT (note->>'deleted')::boolean)
      AND ($3='' OR note->>'project'=$3)
      AND ($4='' OR strpos(lower(concat_ws(' ', note->>'title', note->>'body',
             note->>'project', note->>'tags', note->>'aliases', note->>'attachments')), lower($4))>0)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {condition}"))
        .bind(auth.id)
        .bind(q.include_deleted)
        .bind(&q.project)
        .bind(&q.q)
        .fetch_one(&s.pool)
        .await?;
    let items = sqlx::query_as::<_, Revision>(&format!(
        "SELECT revision,created_at,note {condition} ORDER BY revision DESC LIMIT $5 OFFSET $6"
    ))
    .bind(auth.id)
    .bind(q.include_deleted)
    .bind(&q.project)
    .bind(&q.q)
    .bind(q.limit.unwrap_or(50).clamp(1, 100))
    .bind(q.offset.max(0))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(json!({"items":items,"total":total})))
}

async fn detail(
    State(s): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
) -> Result<Json<Revision>, ApiError> {
    Ok(Json(
        sqlx::query_as(
            "SELECT revision,created_at,note FROM private_revisions
        WHERE user_id=$1 AND note_id=$2 ORDER BY revision DESC LIMIT 1",
        )
        .bind(auth.id)
        .bind(id)
        .fetch_one(&s.pool)
        .await?,
    ))
}

async fn history(
    State(s): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Query(q): Query<Filter>,
) -> Page {
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM private_revisions WHERE user_id=$1 AND note_id=$2",
    )
    .bind(auth.id)
    .bind(id)
    .fetch_one(&s.pool)
    .await?;
    if total == 0 {
        return Err(ApiError::not_found("笔记不存在"));
    }
    let items = sqlx::query_as::<_, Revision>(
        "SELECT revision,created_at,note FROM private_revisions
        WHERE user_id=$1 AND note_id=$2 ORDER BY revision DESC LIMIT $3 OFFSET $4",
    )
    .bind(auth.id)
    .bind(id)
    .bind(q.limit.unwrap_or(50).clamp(1, 100))
    .bind(q.offset.max(0))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(json!({"items":items,"total":total})))
}

async fn version(
    State(s): State<AppState>,
    auth: Auth,
    Path((id, revision)): Path<(Uuid, i64)>,
) -> Result<Json<Revision>, ApiError> {
    Ok(Json(
        sqlx::query_as(
            "SELECT revision,created_at,note FROM private_revisions
        WHERE user_id=$1 AND note_id=$2 AND revision=$3",
        )
        .bind(auth.id)
        .bind(id)
        .bind(revision)
        .fetch_one(&s.pool)
        .await?,
    ))
}

#[derive(Serialize, sqlx::FromRow)]
struct Object {
    size: i64,
    received: i64,
    complete: bool,
}

async fn object_status(
    State(s): State<AppState>,
    auth: Auth,
    Path(hash): Path<String>,
) -> Result<Json<Object>, ApiError> {
    Ok(Json(
        sqlx::query_as(
            "SELECT size, received, complete FROM private_objects
         WHERE user_id=$1 AND sha256=$2 AND (complete OR touched >= now()-interval '7 days')",
        )
        .bind(auth.id)
        .bind(hash)
        .fetch_one(&s.pool)
        .await?,
    ))
}

#[derive(Deserialize)]
struct Part {
    offset: i64,
    size: i64,
}

impl Part {
    fn valid(&self, len: usize) -> bool {
        self.offset >= 0
            && self.offset % CHUNK == 0
            && ((self.size == 0 && self.offset == 0) || self.offset < self.size)
            && (self.size - self.offset).min(CHUNK) == len as i64
    }
}

async fn verify(tx: &mut Tx<'_>, user: Uuid, hash: &str) -> Result<bool, ApiError> {
    let mut rows = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT data FROM private_chunks WHERE user_id=$1 AND sha256=$2 ORDER BY at_byte",
    )
    .bind(user)
    .bind(hash)
    .fetch(&mut **tx);
    let mut digest = Sha256::new();
    while let Some(data) = rows.try_next().await? {
        digest.update(&data);
    }
    Ok(hex::encode(digest.finalize()) == hash)
}

async fn upload(
    State(s): State<AppState>,
    auth: Auth,
    Path(hash): Path<String>,
    Query(part): Query<Part>,
    data: Bytes,
) -> Result<Json<Object>, ApiError> {
    if !zhifu_core::valid_hash(&hash) || !part.valid(data.len()) {
        return Err(ApiError::bad("无效的附件摘要、偏移量或分块长度"));
    }
    let mut tx = s.pool.begin().await?;
    let quota = lock_user(&mut tx, auth.id).await?;
    let old = sqlx::query_as::<_, Object>(
        "SELECT size, received, complete FROM private_objects WHERE user_id=$1 AND sha256=$2",
    )
    .bind(auth.id)
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(old) = old {
        if old.size != part.size || part.offset > old.received {
            return Err(ApiError::conflict("附件大小或偏移量已变动，请重新查询进度"));
        }
        if old.complete || part.offset < old.received {
            // A retry or another device may already have committed this chunk.
            if !old.complete {
                let identical: bool = sqlx::query_scalar(
                    "SELECT data=$4 FROM private_chunks WHERE user_id=$1 AND sha256=$2 AND at_byte=$3",
                ).bind(auth.id).bind(&hash).bind(part.offset).bind(data.as_ref())
                .fetch_one(&mut *tx).await?;
                if !identical {
                    return Err(ApiError::conflict("重传分块内容不一致"));
                }
            }
            tx.commit().await?;
            return Ok(Json(old));
        }
    } else {
        if part.offset != 0 {
            return Err(ApiError::conflict("续传已过期，请从头上传"));
        }
        check_quota(&mut tx, auth.id, quota, part.size).await?;
        sqlx::query(
            "INSERT INTO private_objects(user_id, sha256, size, received) VALUES($1,$2,$3,0)",
        )
        .bind(auth.id)
        .bind(&hash)
        .bind(part.size)
        .execute(&mut *tx)
        .await?;
    }
    if !data.is_empty() {
        sqlx::query("INSERT INTO private_chunks(user_id,sha256,at_byte,data) VALUES($1,$2,$3,$4)")
            .bind(auth.id)
            .bind(&hash)
            .bind(part.offset)
            .bind(data.as_ref())
            .execute(&mut *tx)
            .await?;
    }
    let received = part.offset + data.len() as i64;
    let complete = received == part.size;
    if complete && !verify(&mut tx, auth.id, &hash).await? {
        sqlx::query("DELETE FROM private_objects WHERE user_id=$1 AND sha256=$2")
            .bind(auth.id)
            .bind(&hash)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Err(ApiError::bad("附件摘要不匹配，已释放上传预留空间"));
    }
    sqlx::query(
        "UPDATE private_objects SET received=$3, complete=$4, touched=now()
                 WHERE user_id=$1 AND sha256=$2",
    )
    .bind(auth.id)
    .bind(&hash)
    .bind(received)
    .bind(complete)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Object {
        size: part.size,
        received,
        complete,
    }))
}

#[derive(Default, Deserialize)]
struct Download {
    // No offset streams the entire attachment to the browser. A supplied
    // offset returns one fixed-size chunk so a CLI retry never rewinds a file.
    offset: Option<i64>,
}

async fn download(
    State(s): State<AppState>,
    auth: Auth,
    Path(hash): Path<String>,
    Query(q): Query<Download>,
) -> Result<Response, ApiError> {
    let size: i64 = sqlx::query_scalar(
        "SELECT size FROM private_objects WHERE user_id=$1 AND sha256=$2 AND complete",
    )
    .bind(auth.id)
    .bind(&hash)
    .fetch_one(&s.pool)
    .await?;
    let start = q.offset.unwrap_or(0);
    if start < 0 || start > size || start % CHUNK != 0 {
        return Err(ApiError::bad("非法下载偏移量"));
    }
    let len = if q.offset.is_some() {
        (size - start).min(CHUNK)
    } else {
        size
    };
    let end = start + len;
    // Fetch one chunk per request from the pool. A slow browser holds neither
    // an open DB transaction nor a complete in-memory copy of the file.
    let chunks = stream::try_unfold((s.pool, hash, start), move |(pool, hash, at)| async move {
        if at == end {
            return Ok::<_, std::io::Error>(None);
        }
        let data: Vec<u8> = sqlx::query_scalar(
            "SELECT data FROM private_chunks WHERE user_id=$1 AND sha256=$2 AND at_byte=$3",
        )
        .bind(auth.id)
        .bind(&hash)
        .bind(at)
        .fetch_one(&pool)
        .await
        .map_err(|_| std::io::Error::other("附件读取失败"))?;
        if data.len() as i64 != (end - at).min(CHUNK) {
            return Err(std::io::Error::other("附件块长度错误"));
        }
        let next = at + data.len() as i64;
        Ok(Some((Bytes::from(data), (pool, hash, next))))
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment".to_owned()),
            (header::CONTENT_LENGTH, len.to_string()),
        ],
        Body::from_stream(chunks),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforce_chunk_boundaries_and_zero_byte_files() {
        let mut p = Part {
            offset: 0,
            size: CHUNK + 1,
        };
        assert!(p.valid(CHUNK as usize));
        assert!(!p.valid(1));
        p.offset = CHUNK;
        assert!(p.valid(1));
        p.offset = 1;
        assert!(!p.valid(CHUNK as usize));
        p.offset = -CHUNK;
        assert!(!p.valid(CHUNK as usize));
        p.offset = 0;
        p.size = i64::MIN;
        assert!(!p.valid(0));
        p.size = 0;
        assert!(p.valid(0));
        assert!(!p.valid(1));
    }
}
