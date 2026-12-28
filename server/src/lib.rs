pub mod abs_client;
pub mod config;
pub mod exact_audio;
pub mod hub;
pub mod models;
pub mod mp3;
pub mod mp4;
pub mod quiet;
pub mod splice;
pub mod proxy;
pub mod room;
pub mod ws_handler;

use std::sync::Arc;
use axum::{
    extract::{ws::WebSocketUpgrade, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use tower_http::{
    cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer},
    services::{ServeDir, ServeFile},
};

use abs_client::AbsClient;
use config::Config;
use hub::{new_room_map, RoomMap};

#[derive(Clone)]
pub struct AppState {
    pub rooms: RoomMap,
    pub abs: Arc<AbsClient>,
    pub config: Config,
    pub exact_audio: Arc<exact_audio::ExactAudio>,
}

fn build_cors(config: &Config) -> CorsLayer {
    match &config.cors_origin {
        Some(origin) => {
            let value = origin
                .parse::<axum::http::HeaderValue>()
                .expect("CORS_ORIGIN is not a valid header value");
            CorsLayer::new()
                .allow_origin(AllowOrigin::exact(value))
                .allow_headers(AllowHeaders::list([
                    header::AUTHORIZATION,
                    header::CONTENT_TYPE,
                ]))
                .allow_methods(AllowMethods::list([Method::GET, Method::POST]))
        }
        None => CorsLayer::new(),
    }
}

pub fn build_app(config: Config) -> Router {
    let state = AppState {
        rooms: new_room_map(),
        abs: Arc::new(AbsClient::new(config.abs_base_url.clone())),
        config: config.clone(),
        exact_audio: Default::default(),
    };

    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/api/abs/login", post(abs_login_proxy))
        .route("/api/abs/refresh", post(abs_refresh_proxy))
        .route("/api/abs/logout", post(abs_logout_proxy))
        .route("/api/abs/validate-key", post(abs_validate_key_proxy))
        .nest("/api/abs-proxy", proxy::router())
        .nest("/api/audio", exact_audio::router())
        .route("/api/config", get(api_config))
        .route("/health", get(|| async { "ok" }))
        .fallback_service(
            ServeDir::new(&config.static_dir)
                .append_index_html_on_directories(true)
                .fallback(ServeFile::new(format!("{}/index.html", &config.static_dir))),
        )
        .layer(middleware::from_fn(cache_headers))
        .layer(build_cors(&config))
        .with_state(state)
}

pub async fn run() {
    use tracing_subscriber::EnvFilter;
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::from_default_env()
                .add_directive("abs_party=info".parse().unwrap()),
        )
        .init();

    let config = Config::from_env();
    let bind = config.bind.clone();
    let app = build_app(config);

    tracing::info!("abs-party listening on {bind}");
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("bind failed");
    axum::serve(listener, app).await.unwrap();
}

/// Without Cache-Control browsers guess, and may run an outdated SPA against an updated server.
/// So everything is revalidated, except the build's assets: their file names contain a hash.
async fn cache_headers(req: Request, next: Next) -> Response {
    let is_asset = req.uri().path().starts_with("/assets/");
    let mut resp = next.run(req).await;
    // A missing asset gets the index.html fallback, which must not be cached as that asset
    let is_html = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|ct| ct.as_bytes().starts_with(b"text/html"));
    let value = if is_asset && !is_html && resp.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    resp.headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static(value));
    resp
}

// --- Handlers ---

async fn ws_upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    // Our largest message (create_room) is well under 2 KiB; axum's default allows 64 MiB
    ws.max_message_size(64 * 1024)
        .on_upgrade(move |socket| ws_handler::handle_socket(socket, state))
}

#[derive(serde::Deserialize)]
struct LoginBody {
    username: String,
    password: String,
}

async fn abs_login_proxy(
    State(state): State<AppState>,
    Json(body): Json<LoginBody>,
) -> Response {
    match state.abs.login(&body.username, &body.password).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => abs_auth_error("login", e),
    }
}

#[derive(serde::Deserialize)]
struct RefreshTokenBody {
    refresh_token: String,
}

async fn abs_refresh_proxy(
    State(state): State<AppState>,
    Json(body): Json<RefreshTokenBody>,
) -> Response {
    match state.abs.refresh(&body.refresh_token).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => abs_auth_error("token refresh", e),
    }
}

async fn abs_logout_proxy(
    State(state): State<AppState>,
    Json(body): Json<RefreshTokenBody>,
) -> Response {
    match state.abs.logout(&body.refresh_token).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => abs_auth_error("logout", e),
    }
}

/// 401 only when ABS itself rejected the credentials (the client then signs out). Anything
/// else, like ABS being down or answering in an unknown format, must not look like that.
fn abs_auth_error(what: &str, e: anyhow::Error) -> Response {
    tracing::warn!("ABS {what} failed: {e:#}");
    let abs_status = e.downcast_ref::<reqwest::Error>().and_then(|e| e.status());
    let status = match abs_status.map(|s| s.as_u16()) {
        Some(401) => StatusCode::UNAUTHORIZED,
        Some(429) => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::BAD_GATEWAY,
    };
    (status, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
}

#[derive(serde::Deserialize)]
struct ValidateKeyBody {
    api_key: String,
}

async fn abs_validate_key_proxy(
    State(state): State<AppState>,
    Json(body): Json<ValidateKeyBody>,
) -> Response {
    match state.abs.me(&body.api_key).await {
        Ok(user) => Json(serde_json::json!({
            "token": body.api_key,
            "user": { "id": user.id, "username": user.username, "token": body.api_key }
        }))
        .into_response(),
        Err(e) => {
            tracing::warn!("API key validation failed: {e:#}");
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": format!("Validation failed: {e}") })),
            )
                .into_response()
        }
    }
}

async fn api_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "abs_base_url": state.config.abs_public_url
    }))
}
