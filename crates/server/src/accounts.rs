use crate::{ApiError, ApiResult, AppState, ok, private};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, request::Parts},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool};
use std::time::Instant;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/register", post(register))
        .route("/auth/logout", post(logout))
        .route("/me", get(me))
}

#[derive(Clone, Debug, FromRow, Serialize)]
pub struct Auth {
    pub id: Uuid,
    pub username: String,
    pub role: String,
    pub quota_bytes: i64,
}

impl Auth {
    pub(crate) fn admin(&self) -> Result<(), ApiError> {
        if self.role != "admin" {
            return Err(ApiError::forbidden("需要管理员权限"));
        }
        Ok(())
    }
}

fn unauthorized() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "账号、密码或访问令牌无效")
}

pub fn token_pair() -> (String, Vec<u8>) {
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let hash = Sha256::digest(secret.as_bytes()).to_vec();
    (secret, hash)
}
pub(crate) fn bearer(headers: &HeaderMap) -> Result<Vec<u8>, ApiError> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| s.len() == 64)
        .ok_or_else(unauthorized)?;
    Ok(Sha256::digest(token.as_bytes()).to_vec())
}

impl FromRequestParts<AppState> for Auth {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        sqlx::query_as("SELECT u.id,u.username,u.role,u.quota_bytes FROM users u JOIN sessions s ON s.user_id=u.id
            WHERE NOT u.disabled AND s.token_hash=$1 AND s.expires_at>now()")
            .bind(bearer(&parts.headers)?).fetch_optional(&state.pool).await?.ok_or_else(unauthorized)
    }
}

pub async fn audit(
    conn: &mut PgConnection,
    actor: &str,
    action: &str,
    target: impl ToString,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO audit(id,actor,action,target) VALUES($1,$2,$3,$4)")
        .bind(Uuid::new_v4())
        .bind(actor)
        .bind(action)
        .bind(target.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn user_json(pool: &PgPool, id: Uuid) -> Result<Value, ApiError> {
    let mut user: Value = sqlx::query_scalar(
        "SELECT to_jsonb(u) FROM
        (SELECT id,username,role,disabled,quota_bytes,created_at FROM users WHERE id=$1) u",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    user["usage_bytes"] = json!(private::usage(pool, id).await?);
    Ok(user)
}

async fn me(State(state): State<AppState>, auth: Auth) -> ApiResult {
    Ok(Json(user_json(&state.pool, auth.id).await?))
}

fn valid_password(password: &str) -> bool {
    password.len() <= 1024 && password.chars().count() >= 12
}

async fn password_task<T: Send + 'static>(
    state: &AppState,
    task: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let permit = state
        .hashing
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::TOO_MANY_REQUESTS, "登录繁忙，请稍后重试"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        task()
    })
    .await
    .map_err(|_| ApiError::internal())?
}

async fn hash(state: &AppState, password: String) -> Result<String, ApiError> {
    if !valid_password(&password) {
        return Err(ApiError::bad("密码至少 12 个字符且不得超过 1024 字节"));
    }
    password_task(state, move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|p| p.to_string())
            .map_err(|_| ApiError::internal())
    })
    .await
}

pub async fn bootstrap(state: &AppState, password: Option<String>) -> Result<(), ApiError> {
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM users WHERE role='admin' AND NOT disabled)",
    )
    .fetch_one(&state.pool)
    .await?
    {
        return Ok(());
    }
    let phc = hash(
        state,
        password.ok_or_else(|| ApiError::bad("首次启动需要设置 ZHIFU_ADMIN_PASSWORD"))?,
    )
    .await?;
    sqlx::query("INSERT INTO users(id,username,role,password_hash) VALUES($1,'admin','admin',$2) ON CONFLICT DO NOTHING")
        .bind(Uuid::new_v4()).bind(phc).execute(&state.pool).await?;
    Ok(())
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
    invite: Option<String>,
}

fn validate(state: &AppState, c: &Credentials) -> Result<(), ApiError> {
    if !(2..=64).contains(&c.username.chars().count())
        || !c
            .username
            .chars()
            .all(|s| s.is_alphanumeric() || "_.-@".contains(s))
        || c.password.len() > 1024
    {
        return Err(ApiError::bad(
            "用户名需为 2–64 个字母、数字、中文或 _.-@，密码不超过 1024 字节",
        ));
    }
    let mut map = state.attempts.lock().map_err(|_| ApiError::internal())?;
    map.retain(|_, (start, _)| start.elapsed().as_secs() < 60);
    if map.len() >= 4096 {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "稍后重试"));
    }
    let (_, n) = map.entry(c.username.clone()).or_insert((Instant::now(), 0));
    *n += 1;
    if *n > 10 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "一分钟内访问过多，请稍后重试",
        ));
    }
    Ok(())
}

async fn register(State(state): State<AppState>, Json(c): Json<Credentials>) -> ApiResult {
    if c.username.eq_ignore_ascii_case("admin") || c.username.eq_ignore_ascii_case("system") {
        return Err(ApiError::bad("该用户名为保留名称"));
    }
    validate(&state, &c)?;
    let invite = c
        .invite
        .filter(|v| v.len() == 64)
        .ok_or_else(|| ApiError::bad("需要邀请码"))?;
    let mut tx = state.pool.begin().await?;
    let used = sqlx::query("DELETE FROM invitations WHERE token_hash=$1 AND expires_at>now()")
        .bind(Sha256::digest(invite.as_bytes()).to_vec())
        .execute(&mut *tx)
        .await?;
    if used.rows_affected() != 1 {
        return Err(ApiError::forbidden("邀请无效或已过期"));
    }
    let id = Uuid::new_v4();
    let phc = hash(&state, c.password).await?;
    sqlx::query("INSERT INTO users(id,username,role,password_hash) VALUES ($1,$2,'member',$3)")
        .bind(id)
        .bind(&c.username)
        .bind(phc)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &c.username, "account.register", id).await?;
    let token = issue_token(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"token":token,"user":user_json(&state.pool,id).await?}),
    ))
}

async fn issue_token(conn: &mut PgConnection, id: Uuid) -> Result<String, ApiError> {
    let (token, hash) = token_pair();
    sqlx::query("INSERT INTO sessions(token_hash,user_id) VALUES ($1,$2)")
        .bind(hash)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(token)
}

async fn login(State(state): State<AppState>, Json(c): Json<Credentials>) -> ApiResult {
    validate(&state, &c)?;
    // Verify a real Argon2 hash on unknown names as well.
    let (id, phc, found): (Uuid, String, bool) = sqlx::query_as(
        "SELECT id,password_hash,username=$1 AND NOT disabled FROM users
         WHERE username=$1 OR username='admin' ORDER BY (username=$1) DESC LIMIT 1",
    )
    .bind(&c.username)
    .fetch_one(&state.pool)
    .await?;
    let valid = password_task(&state, move || {
        let parsed = PasswordHash::new(&phc).map_err(|_| ApiError::internal())?;
        Ok(Argon2::default()
            .verify_password(c.password.as_bytes(), &parsed)
            .is_ok())
    })
    .await?;
    if !valid || !found {
        return Err(unauthorized());
    }
    state
        .attempts
        .lock()
        .map_err(|_| ApiError::internal())?
        .remove(&c.username);
    let mut tx = state.pool.begin().await?;
    let active: bool = sqlx::query_scalar("SELECT NOT disabled FROM users WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if !active {
        return Err(unauthorized());
    }
    let token = issue_token(&mut tx, id).await?;
    audit(&mut tx, &c.username, "account.login", id).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"token":token,"user":user_json(&state.pool,id).await?}),
    ))
}

async fn logout(State(state): State<AppState>, auth: Auth, headers: HeaderMap) -> ApiResult {
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
        .bind(bearer(&headers)?)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &auth.username, "account.logout", auth.id).await?;
    tx.commit().await?;
    Ok(ok())
}
