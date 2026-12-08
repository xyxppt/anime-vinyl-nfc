mod auth;
mod firestore;
mod policy;

use auth::{FirebaseClaims, FirebaseTokenVerifier, bearer_token, is_admin};
use axum::{Json, Router, extract::State, http::HeaderValue, routing::get};
use serde::Serialize;
use std::{env, net::SocketAddr, sync::Arc};
use tokio::net::TcpListener;
use tower_http::{
    cors::{AllowOrigin, Any, CorsLayer},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
struct AppState {
    service_name: Arc<str>,
    token_verifier: Arc<FirebaseTokenVerifier>,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: String,
    version: &'static str,
    firebase_auth_configured: bool,
}

#[derive(Serialize)]
struct MeResponse {
    uid: String,
    email: Option<String>,
    email_verified: bool,
    admin: bool,
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: state.service_name.to_string(),
        version: env!("CARGO_PKG_VERSION"),
        firebase_auth_configured: env::var("FIREBASE_PROJECT_ID").is_ok(),
    })
}

async fn me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<MeResponse>, auth::AuthError> {
    let token = bearer_token(&headers)?;
    let claims: FirebaseClaims = state.token_verifier.verify(token).await?;
    Ok(Json(MeResponse {
        uid: claims.sub.clone(),
        email: claims.email,
        email_verified: claims.email_verified.unwrap_or(false),
        admin: is_admin(&claims.sub),
    }))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("anime_vinyl_api=info,tower_http=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let port = env::var("PORT")
        .unwrap_or_else(|_| "8080".to_string())
        .parse::<u16>()?;
    let state = AppState {
        service_name: Arc::from("anime-vinyl-api"),
        token_verifier: Arc::new(FirebaseTokenVerifier::new()),
    };

    let allowed_origin = HeaderValue::from_static("https://xyxppt.github.io");
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::exact(allowed_origin))
        .allow_methods([axum::http::Method::GET, axum::http::Method::OPTIONS])
        .allow_headers(Any);

    let app = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/me", get(me))
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let address = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(address).await?;
    tracing::info!("Anime Vinyl API listening on {address}");
    axum::serve(listener, app).await?;
    Ok(())
}
