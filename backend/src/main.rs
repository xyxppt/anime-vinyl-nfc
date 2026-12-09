mod auth;
mod firestore;
mod policy;

use auth::{FirebaseClaims, FirebaseTokenVerifier, bearer_token, configured_admin_uids};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    body::Body,
    extract::DefaultBodyLimit,
};
use firestore::{
    FirestoreError, FirestoreRestClient, decode_document_field, parse_feature_flags,
    user_is_banned,
};
use policy::{Operation, PolicyContext, authorize};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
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

#[derive(Serialize)]
struct PlaylistResponse {
    playlists: Value,
    history: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaylistPatch {
    playlists: Option<Value>,
    history: Option<Value>,
}

fn firestore_error_response(error: FirestoreError) -> Response {
    let status = match error {
        FirestoreError::Http { status, .. } if status == StatusCode::FORBIDDEN => StatusCode::FORBIDDEN,
        FirestoreError::Http { status, .. } if status == StatusCode::UNAUTHORIZED => StatusCode::UNAUTHORIZED,
        FirestoreError::Http { status, .. } if status == StatusCode::CONFLICT => StatusCode::CONFLICT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, "Firestore request failed").into_response()
}

async fn get_my_playlists(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<PlaylistResponse>, Response> {
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state
        .token_verifier
        .verify(token)
        .await
        .map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;

    let document = firestore
        .get_document_optional(token, "playlists", &claims.sub)
        .await
        .map_err(firestore_error_response)?;

    let playlists = decode_document_field(document.as_ref(), "playlists");
    let history = decode_document_field(document.as_ref(), "history");

    Ok(Json(PlaylistResponse {
        playlists: if playlists.is_array() { playlists } else { Value::Array(Vec::new()) },
        history: if history.is_array() { history } else { Value::Array(Vec::new()) },
    }))
}

async fn patch_my_playlists(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(patch): Json<PlaylistPatch>,
) -> Result<Json<PlaylistResponse>, Response> {
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state
        .token_verifier
        .verify(token)
        .await
        .map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;

    if patch.playlists.is_none() && patch.history.is_none() {
        return Err((StatusCode::BAD_REQUEST, "At least one field is required").into_response());
    }
    if patch.playlists.as_ref().is_some_and(|value| !value.is_array())
        || patch.history.as_ref().is_some_and(|value| !value.is_array())
    {
        return Err((StatusCode::BAD_REQUEST, "playlists and history must be arrays").into_response());
    }
    if patch.playlists.as_ref().and_then(Value::as_array).is_some_and(|values| values.len() > 500)
        || patch.history.as_ref().and_then(Value::as_array).is_some_and(|values| values.len() > 100)
    {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "Playlist or history limit exceeded").into_response());
    }

    let feature_document = firestore
        .get_document_optional(token, "config", "features")
        .await
        .map_err(firestore_error_response)?;
    let features = parse_feature_flags(feature_document.as_ref());

    // The original Firestore rule intentionally does not add a banned-user
    // restriction to playlists/{uid} writes. Keep that exact behavior here.
    let policy = PolicyContext::from_verified_claims(
        Some(&claims),
        &configured_admin_uids(),
        false,
        &features,
    );

    let existing = firestore
        .get_document_optional(token, "playlists", &claims.sub)
        .await
        .map_err(firestore_error_response)?;
    let operation = if existing.is_some() { Operation::Update } else { Operation::Create };

    if !authorize("playlists", &claims.sub, operation, None, None, &policy) {
        return Err((StatusCode::FORBIDDEN, "Playlist sync is not permitted").into_response());
    }

    let mut fields = Map::new();
    if let Some(playlists) = patch.playlists {
        fields.insert("playlists".to_string(), playlists);
    }
    if let Some(history) = patch.history {
        fields.insert("history".to_string(), history);
    }

    let saved = firestore
        .merge_document_fields(token, "playlists", &claims.sub, &fields)
        .await
        .map_err(firestore_error_response)?;

    let playlists = decode_document_field(Some(&saved), "playlists");
    let history = decode_document_field(Some(&saved), "history");
    Ok(Json(PlaylistResponse {
        playlists: if playlists.is_array() { playlists } else { Value::Array(Vec::new()) },
        history: if history.is_array() { history } else { Value::Array(Vec::new()) },
    }))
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
        .allow_methods([axum::http::Method::GET, axum::http::Method::PATCH, axum::http::Method::OPTIONS])
        .allow_headers(Any);

    let app = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/me", get(me))
        .route("/api/v1/playlists/me", get(get_my_playlists).patch(patch_my_playlists))
        .with_state(state)
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let address = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(address).await?;
    tracing::info!("Anime Vinyl API listening on {address}");
    axum::serve(listener, app).await?;
    Ok(())
}
