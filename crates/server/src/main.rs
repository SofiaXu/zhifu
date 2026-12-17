mod accounts;
mod admin;
mod exchange;
mod harness;
mod private;
mod team;
mod worker;

use accounts::Auth;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, sync::Arc, time::Duration};
use tower_http::services::ServeDir;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    model: Arc<harness::Model>,
    hashing: Arc<tokio::sync::Semaphore>,
    attempts: Arc<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, u32)>>>,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            model: Arc::new(harness::Model::from_env()),
            hashing: Arc::new(tokio::sync::Semaphore::new(4)),
            attempts: Default::default(),
        }
    }
}

#[derive(Debug)]
pub struct ApiError(StatusCode, String);

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.0, self.1)
    }
}
impl std::error::Error for ApiError {}

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        Self(code, msg.into())
    }
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, msg)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }
    fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "服务暂不可用")
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => Self::not_found("记录不存在"),
            sqlx::Error::Database(err) if err.is_unique_violation() => Self::conflict("记录已存在"),
            error => {
                let code = error.as_database_error().and_then(|d| d.code());
                eprintln!("Database operation failed (SQLSTATE {:?})", code);
                Self::internal()
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

fn ok() -> Json<Value> {
    Json(json!({"ok":true}))
}

async fn health(State(state): State<AppState>) -> ApiResult {
    sqlx::query("SELECT 1").execute(&state.pool).await?;
    Ok(ok())
}

async fn headers(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    if api
        && res.status().is_client_error()
        && !res
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"application/json"))
    {
        res = ApiError::new(res.status(), "请求格式、参数或路径无效").into_response();
    }
    let h = res.headers_mut();
    if api {
        h.insert("cache-control", "no-store".parse().unwrap());
    }
    h.insert("referrer-policy", "no-referrer".parse().unwrap());
    h.insert("x-content-type-options", "nosniff".parse().unwrap());
    h.insert("content-security-policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' blob:; font-src 'self' data:; frame-ancestors 'none'; object-src 'none'; base-uri 'none'".parse().unwrap());
    res
}

fn app(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(accounts::routes())
        .merge(admin::routes())
        .merge(exchange::routes())
        .merge(team::routes())
        .merge(private::routes())
        .fallback(|| async { ApiError::not_found("接口不存在") });
    let web_dir = env::var("WEB_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "web/dist".into());
    Router::new()
        .route("/health", get(health))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(web_dir))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .layer(middleware::from_fn(headers))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = PgPoolOptions::new()
        .max_connections(16)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&env::var("DATABASE_URL")?)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    let state = AppState::new(pool);
    accounts::bootstrap(&state, env::var("ZHIFU_ADMIN_PASSWORD").ok()).await?;
    let listen = env::var("ZHIFU_LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    println!("Zhifu listening on {listen}");
    tokio::spawn(worker::run(state.clone()));
    axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
