mod auth;
mod firestore;
mod policy;

use auth::{FirebaseClaims, FirebaseTokenVerifier, bearer_token, configured_admin_uids};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use firestore::{FirestoreRestClient, parse_feature_flags, user_is_banned};
use policy::PolicyContext;
use serde::Serialize;
use std::{collections::HashMap, env, net::SocketAddr, sync::Arc};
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
    firestore: Option<Arc<FirestoreRestClient>>,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: String,
    version: &'static str,
    firebase_auth_configured: bool,
    firestore_configured: bool,
}

#[derive(Serialize)]
struct MeResponse {
    uid: String,
    email: Option<String>,
    email_verified: bool,
    admin: bool,
    banned: bool,
    features: HashMap<String, bool>,
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: state.service_name.to_string(),
        version: env!("CARGO_PKG_VERSION"),
        firebase_auth_configured: env::var("FIREBASE_PROJECT_ID").is_ok(),
        firestore_configured: state.firestore.is_some(),
    })
}

async fn me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<MeResponse>, Response> {
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims: FirebaseClaims = state
        .token_verifier
        .verify(token)
        .await
        .map_err(IntoResponse::into_response)?;

    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Firestore is not configured",
        )
            .into_response()
    })?;

    // Read the signed-in user's own profile. A missing profile is not banned;
    // any other Firestore error fails closed rather than assuming safe status.
    let user_document = firestore
        .get_document_optional(token, "users", &claims.sub)
        .await
        .map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Unable to load account policy",
            )
                .into_response()
        })?;

    // config/features is publicly readable under the existing Firestore rules.
    // A missing document or missing feature key defaults to enabled, exactly
    // as featureOn() does in the supplied rules.
    let feature_document = firestore
        .get_document_optional(token, "config", "features")
        .await
        .map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Unable to load feature configuration",
            )
                .into_response()
        })?;

    let banned = user_is_banned(user_document.as_ref());
    let features = parse_feature_flags(feature_document.as_ref());
    let admin_uids = configured_admin_uids();
    let policy = PolicyContext::from_verified_claims(
        Some(&claims),
        &admin_uids,
        banned,
        &features,
    );

    let admin = policy.is_admin();
    let banned = policy.is_banned();

    Ok(Json(MeResponse {
        uid: claims.sub.clone(),
        email: claims.email.clone(),
        email_verified: claims.email_verified.unwrap_or(false),
        admin,
        banned,
        features,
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
        firestore: FirestoreRestClient::from_env().ok().map(Arc::new),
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
