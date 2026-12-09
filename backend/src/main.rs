mod auth;
mod firestore;
mod policy;

use auth::{FirebaseClaims, FirebaseTokenVerifier, bearer_token, configured_admin_uids};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
    extract::DefaultBodyLimit,
};
use firestore::{
    FirestoreError, FirestoreRestClient, decode_document_field, decode_document_fields,
    encode_firestore_value, parse_feature_flags, user_is_banned,
};
use policy::{Operation, PolicyContext, authorize};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::HashMap, env, net::SocketAddr, sync::Arc, time::{SystemTime, UNIX_EPOCH}};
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


#[derive(Deserialize)]
struct PosterListQuery {
    limit: Option<usize>,
    start_after: Option<String>,
}

fn firestore_document_with_id(document: &Value) -> Value {
    let mut item = decode_document_fields(document);
    if let Some(object) = item.as_object_mut() {
        if let Some(name) = document.get("name").and_then(Value::as_str) {
            if let Some(id) = name.rsplit('/').next() {
                object.insert("id".to_string(), Value::String(id.to_string()));
            }
        }
    }
    item
}

fn poster_collection_default_limit(collection: &str) -> Option<usize> {
    match collection {
        "movies" => Some(300),
        "bonuses" => Some(500),
        "cinemas" => Some(200),
        "branches" => Some(800),
        "stock_reports" => Some(800),
        _ => None,
    }
}

async fn list_poster_collection(
    State(state): State<AppState>,
    Path(collection): Path<String>,
    Query(query): Query<PosterListQuery>,
) -> Result<Json<Vec<Value>>, Response> {
    let default_limit = poster_collection_default_limit(&collection)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Unknown poster collection").into_response())?;
    let limit = query.limit.unwrap_or(default_limit);
    if !(1..=1000).contains(&limit) {
        return Err((StatusCode::BAD_REQUEST, "limit must be between 1 and 1000").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let documents = firestore.query_collection_public_page(
        &collection, limit, query.start_after.as_deref()
    ).await.map_err(firestore_error_response)?;
    Ok(Json(documents.iter().map(firestore_document_with_id).collect()))
}

async fn list_my_poster_submissions(
    State(state): State<AppState>,
    Path(collection): Path<String>,
    headers: HeaderMap,
    Query(query): Query<PosterListQuery>,
) -> Result<Json<Vec<Value>>, Response> {
    let field = match collection.as_str() {
        "movies" | "bonuses" => "createdBy",
        "stock_reports" => "reporterUid",
        _ => return Err((StatusCode::NOT_FOUND, "Unknown submission collection").into_response()),
    };
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let limit = query.limit.unwrap_or(match collection.as_str() {
        "movies" => 100,
        "bonuses" | "stock_reports" => 200,
        _ => 100,
    });
    if !(1..=300).contains(&limit) {
        return Err((StatusCode::BAD_REQUEST, "limit must be between 1 and 300").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let documents = firestore.query_collection_equal_page(
        token, &collection, field, &claims.sub, limit, query.start_after.as_deref()
    ).await.map_err(firestore_error_response)?;
    Ok(Json(documents.iter().map(firestore_document_with_id).collect()))
}

async fn list_my_favorites(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PosterListQuery>,
) -> Result<Json<Vec<Value>>, Response> {
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let limit = query.limit.unwrap_or(300);
    if !(1..=300).contains(&limit) {
        return Err((StatusCode::BAD_REQUEST, "limit must be between 1 and 300").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let documents = firestore.query_collection_equal_page(
        token, "favorites", "uid", &claims.sub, limit, query.start_after.as_deref()
    ).await.map_err(firestore_error_response)?;
    Ok(Json(documents.iter().map(firestore_document_with_id).collect()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MovieCreate {
    title: String,
    #[serde(default)]
    poster_url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BonusCreate {
    movie_id: String,
    title: String,
    #[serde(default = "default_bonus_type")]
    bonus_type: String,
}

fn default_bonus_type() -> String { "其他".to_string() }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CinemaCreate {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BranchCreate {
    cinema_id: String,
    name: String,
    city: String,
    #[serde(default)]
    address: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StockReportCreate {
    bonus_id: String,
    branch_id: String,
    stock_status: String,
    #[serde(default)]
    note: String,
}

fn new_document_id() -> String {
    format!("d{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos())
}

async fn create_poster_document(
    state: &AppState,
    token: &str,
    claims: &FirebaseClaims,
    collection: &str,
    id: &str,
    data: Value,
) -> Result<Value, Response> {
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(claims), &admins, banned, &features);
    if !authorize(collection, id, Operation::Create, None, Some(&data), &context) {
        return Err((StatusCode::FORBIDDEN, "Creating this item is not permitted").into_response());
    }
    let fields = data.as_object().ok_or_else(|| {
        (StatusCode::BAD_REQUEST, "Invalid document").into_response()
    })?;
    let encoded = fields.iter().map(|(key, value)| {
        (key.clone(), encode_firestore_value(value))
    }).collect::<Map<String, Value>>();
    let saved = firestore.create_document(
        token, collection, id, &serde_json::json!({ "fields": encoded })
    ).await.map_err(firestore_error_response)?;
    Ok(firestore_document_with_id(&saved))
}

async fn create_movie(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<MovieCreate>,
) -> Result<(StatusCode, Json<Value>), Response> {
    let title = payload.title.trim();
    if title.is_empty() || title.chars().count() > 100 || payload.poster_url.len() > 2048
        || (!payload.poster_url.is_empty()
            && !payload.poster_url.starts_with("https://")
            && !payload.poster_url.starts_with("http://"))
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid movie data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let admins = configured_admin_uids();
    let empty_features = HashMap::new();
    let admin_context = PolicyContext::from_verified_claims(Some(&claims), &admins, false, &empty_features);
    let status = if admin_context.is_admin() { "published" } else { "pending" };
    let data = serde_json::json!({
        "title": title,
        "posterUrl": payload.poster_url.trim(),
        "status": status,
        "createdBy": claims.sub,
        "createdAt": now_iso()
    });
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "movies", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn create_bonus(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<BonusCreate>,
) -> Result<(StatusCode, Json<Value>), Response> {
    let title = payload.title.trim();
    if payload.movie_id.is_empty() || payload.movie_id.len() > 128
        || title.is_empty() || title.chars().count() > 60
        || payload.bonus_type.chars().count() > 40
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid bonus data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let data = serde_json::json!({
        "movieId": payload.movie_id,
        "title": title,
        "type": payload.bonus_type,
        "status": "published",
        "createdBy": claims.sub,
        "createdAt": now_iso()
    });
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "bonuses", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn create_cinema(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CinemaCreate>,
) -> Result<(StatusCode, Json<Value>), Response> {
    let name = payload.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err((StatusCode::BAD_REQUEST, "Invalid cinema name").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let data = serde_json::json!({
        "name": name,
        "status": "published",
        "createdAt": now_iso(),
        "createdBy": claims.sub
    });
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "cinemas", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn create_branch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<BranchCreate>,
) -> Result<(StatusCode, Json<Value>), Response> {
    if payload.cinema_id.is_empty() || payload.cinema_id.len() > 128
        || payload.name.trim().is_empty() || payload.name.chars().count() > 100
        || payload.city.trim().is_empty() || payload.city.chars().count() > 40
        || payload.address.chars().count() > 300
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid branch data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let data = serde_json::json!({
        "cinemaId": payload.cinema_id,
        "name": payload.name.trim(),
        "city": payload.city.trim(),
        "address": payload.address.trim(),
        "status": "published",
        "createdAt": now_iso(),
        "createdBy": claims.sub
    });
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "branches", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn create_favorite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut fields): Json<Map<String, Value>>,
) -> Result<(StatusCode, Json<Value>), Response> {
    if fields.len() > 40 {
        return Err((StatusCode::BAD_REQUEST, "Too many favorite fields").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    // The owner UID always comes from the verified token, never from client input.
    fields.insert("uid".to_string(), Value::String(claims.sub.clone()));
    let data = Value::Object(fields);
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "favorites", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn create_stock_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<StockReportCreate>,
) -> Result<(StatusCode, Json<Value>), Response> {
    let note = payload.note.trim();
    if payload.bonus_id.is_empty() || payload.bonus_id.len() > 128
        || payload.branch_id.is_empty() || payload.branch_id.len() > 128
        || !["尚有庫存", "已兌換完畢"].contains(&payload.stock_status.as_str())
        || note.chars().count() > 200
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid stock report data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let data = serde_json::json!({
        "bonusId": payload.bonus_id,
        "branchId": payload.branch_id,
        "stockStatus": payload.stock_status,
        "note": note,
        "status": "approved",
        "reporterUid": claims.sub,
        "createdAt": now_iso()
    });
    let id = new_document_id();
    let saved = create_poster_document(&state, token, &claims, "stock_reports", &id, data).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PosterDocumentPatch {
    fields: Map<String, Value>,
}

async fn patch_poster_document(
    State(state): State<AppState>,
    Path((collection, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(payload): Json<PosterDocumentPatch>,
) -> Result<Json<Value>, Response> {
    if !["movies", "bonuses", "stock_reports", "cinemas", "branches", "favorites"].contains(&collection.as_str())
        || payload.fields.is_empty()
        || payload.fields.len() > 40
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid poster update").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing_doc = firestore.get_document_optional(token, &collection, &id).await
        .map_err(firestore_error_response)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Poster document not found").into_response())?;
    let existing = decode_document_fields(&existing_doc);
    let mut incoming = existing.clone();
    for (key, value) in &payload.fields {
        incoming.as_object_mut().expect("document object").insert(key.clone(), value.clone());
    }
    if !authorize(&collection, &id, Operation::Update, Some(&existing), Some(&incoming), &context) {
        return Err((StatusCode::FORBIDDEN, "Updating this item is not permitted").into_response());
    }
    let encoded = payload.fields.iter().map(|(key, value)| {
        (key.clone(), encode_firestore_value(value))
    }).collect::<Map<String, Value>>();
    let saved = firestore.patch_document_fields(token, &collection, &id, &encoded).await
        .map_err(firestore_error_response)?;
    Ok(Json(firestore_document_with_id(&saved)))
}

async fn query_equal_all_pages(
    firestore: &FirestoreRestClient,
    token: &str,
    collection: &str,
    field: &str,
    value: &str,
) -> Result<Vec<Value>, FirestoreError> {
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = firestore.query_collection_equal_page(
            token, collection, field, value, 500, cursor.as_deref()
        ).await?;
        if page.is_empty() { break; }
        let last_id = page.last()
            .and_then(|doc| doc.get("name"))
            .and_then(Value::as_str)
            .and_then(|name| name.rsplit('/').next())
            .map(str::to_string);
        let page_len = page.len();
        all.extend(page);
        if page_len < 500 { break; }
        let Some(next_cursor) = last_id else { break; };
        cursor = Some(next_cursor);
    }
    Ok(all)
}

async fn delete_poster_document(
    State(state): State<AppState>,
    Path((collection, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, Response> {
    if !["movies", "bonuses", "stock_reports", "cinemas", "branches", "favorites"].contains(&collection.as_str()) {
        return Err((StatusCode::NOT_FOUND, "Unknown poster collection").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing_doc = firestore.get_document_optional(token, &collection, &id).await
        .map_err(firestore_error_response)?;
    let existing = existing_doc.as_ref().map(decode_document_fields);
    if !authorize(&collection, &id, Operation::Delete, existing.as_ref(), None, &context) {
        return Err((StatusCode::FORBIDDEN, "Deleting this item is not permitted").into_response());
    }

    // Match the original poster.js behavior: attempt related deletes first,
    // but keep going when the caller lacks permission for someone else's record.
    if collection == "movies" {
        let related_bonuses = query_equal_all_pages(
            firestore, token, "bonuses", "movieId", &id
        ).await.map_err(firestore_error_response)?;
        for bonus_doc in related_bonuses {
            let bonus_id = bonus_doc.get("name").and_then(Value::as_str)
                .and_then(|name| name.rsplit('/').next()).unwrap_or_default();
            if bonus_id.is_empty() { continue; }
            let related_reports = query_equal_all_pages(
                firestore, token, "stock_reports", "bonusId", bonus_id
            ).await.map_err(firestore_error_response)?;
            for report_doc in related_reports {
                let report_id = report_doc.get("name").and_then(Value::as_str)
                    .and_then(|name| name.rsplit('/').next()).unwrap_or_default();
                if !report_id.is_empty() {
                    let _ = firestore.delete_document(token, "stock_reports", report_id).await;
                }
            }
            let _ = firestore.delete_document(token, "bonuses", bonus_id).await;
        }
    } else if collection == "bonuses" {
        let related_reports = query_equal_all_pages(
            firestore, token, "stock_reports", "bonusId", &id
        ).await.map_err(firestore_error_response)?;
        for report_doc in related_reports {
            let report_id = report_doc.get("name").and_then(Value::as_str)
                .and_then(|name| name.rsplit('/').next()).unwrap_or_default();
            if !report_id.is_empty() {
                let _ = firestore.delete_document(token, "stock_reports", report_id).await;
            }
        }
    }

    if existing_doc.is_some() {
        firestore.delete_document(token, &collection, &id).await.map_err(firestore_error_response)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedWrite {
    n: Value,
    cs: Value,
    s: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExploreWrite {
    name: String,
    #[serde(default)]
    owner_name: String,
    songs: Vec<Value>,
    #[serde(default)]
    custom_style: Value,
    #[serde(default)]
    cover_url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportWrite {
    target: String,
    name: String,
    reason: String,
}

async fn load_policy_inputs(
    state: &AppState,
    token: &str,
    uid: &str,
) -> Result<(bool, HashMap<String, bool>), Response> {
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let user = firestore.get_document_optional(token, "users", uid).await
        .map_err(firestore_error_response)?;
    let config = firestore.get_document_optional(token, "config", "features").await
        .map_err(firestore_error_response)?;
    Ok((user_is_banned(user.as_ref()), parse_feature_flags(config.as_ref())))
}

fn valid_share_id(id: &str) -> bool {
    (6..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn now_iso() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00.000Z".to_string())
}

async fn get_shared(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid share ID").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let document = firestore.get_document_public("shared", &id).await
        .map_err(firestore_error_response)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Shared playlist not found").into_response())?;
    Ok(Json(decode_document_fields(&document)))
}

async fn put_shared(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<SharedWrite>,
) -> Result<Json<Value>, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid share ID").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing = firestore.get_document_optional(token, "shared", &id).await
        .map_err(firestore_error_response)?;
    let old = existing.as_ref().map(decode_document_fields);
    let mut incoming = serde_json::json!({
        "owner": claims.sub,
        "n": payload.n,
        "cs": payload.cs,
        "s": payload.s,
        "u": format!("{}", now_millis())
    });
    let operation = if existing.is_some() { Operation::Update } else { Operation::Create };
    if !authorize("shared", &id, operation, old.as_ref(), Some(&incoming), &context) {
        return Err((StatusCode::FORBIDDEN, "Sharing is not permitted").into_response());
    }
    let fields = incoming.as_object_mut().expect("object payload").clone();
    let saved = firestore.merge_document_fields(token, "shared", &id, &fields).await
        .map_err(firestore_error_response)?;
    Ok(Json(decode_document_fields(&saved)))
}

async fn delete_shared(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid share ID").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing = firestore.get_document_optional(token, "shared", &id).await
        .map_err(firestore_error_response)?;
    let old = existing.as_ref().map(decode_document_fields);
    if !authorize("shared", &id, Operation::Delete, old.as_ref(), None, &context) {
        return Err((StatusCode::FORBIDDEN, "Deleting this share is not permitted").into_response());
    }
    if existing.is_some() {
        firestore.delete_document(token, "shared", &id).await.map_err(firestore_error_response)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ExploreListQuery {
    limit: Option<usize>,
}

async fn list_explore(
    State(state): State<AppState>,
    Query(query): Query<ExploreListQuery>,
) -> Result<Json<Vec<Value>>, Response> {
    let limit = query.limit.unwrap_or(30);
    if !(1..=30).contains(&limit) {
        return Err((StatusCode::BAD_REQUEST, "limit must be between 1 and 30").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let documents = firestore.query_collection_public(
        "explore_playlists",
        "updatedAt",
        true,
        limit,
    ).await.map_err(firestore_error_response)?;
    let items = documents.iter().map(|document| {
        let mut item = decode_document_fields(document);
        if let Some(object) = item.as_object_mut() {
            if let Some(name) = document.get("name").and_then(Value::as_str) {
                if let Some(id) = name.rsplit('/').next() {
                    object.insert("_id".to_string(), Value::String(id.to_string()));
                }
            }
        }
        item
    }).collect();
    Ok(Json(items))
}

async fn get_explore(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid playlist ID").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let document = firestore.get_document_public("explore_playlists", &id).await
        .map_err(firestore_error_response)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Public playlist not found").into_response())?;
    Ok(Json(decode_document_fields(&document)))
}

async fn put_explore(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<ExploreWrite>,
) -> Result<Json<Value>, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid playlist ID").into_response());
    }
    if payload.name.chars().count() > 200
        || payload.owner_name.chars().count() > 20
        || payload.songs.len() > 500
        || payload.songs.is_empty()
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid public playlist data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing = firestore.get_document_optional(token, "explore_playlists", &id).await
        .map_err(firestore_error_response)?;
    let old = existing.as_ref().map(decode_document_fields);
    let views = old.as_ref().and_then(|v| v.get("views")).and_then(Value::as_u64).unwrap_or(0);
    let incoming = serde_json::json!({
        "id": id,
        "name": payload.name,
        "ownerName": payload.owner_name,
        "ownerUid": claims.sub,
        "songsCount": payload.songs.len(),
        "coverUrl": payload.cover_url,
        "songs": payload.songs,
        "customStyle": payload.custom_style,
        "updatedAt": now_millis().to_string(),
        "views": views
    });
    let operation = if existing.is_some() { Operation::Update } else { Operation::Create };
    if !authorize("explore_playlists", &id, operation, old.as_ref(), Some(&incoming), &context) {
        return Err((StatusCode::FORBIDDEN, "Publishing this playlist is not permitted").into_response());
    }
    let fields = incoming.as_object().expect("object payload").iter()
        .map(|(k, v)| (k.clone(), v.clone())).collect::<Map<String, Value>>();
    let saved = firestore.merge_document_fields(token, "explore_playlists", &id, &fields).await
        .map_err(firestore_error_response)?;
    Ok(Json(decode_document_fields(&saved)))
}

async fn increment_explore_view(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid playlist ID").into_response());
    }
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let existing = firestore.get_document_public("explore_playlists", &id).await
        .map_err(firestore_error_response)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Public playlist not found").into_response())?;
    let mut updated = decode_document_fields(&existing);
    let old_views = updated.get("views").and_then(Value::as_i64).unwrap_or(0);
    let next_views = old_views.checked_add(1)
        .ok_or_else(|| (StatusCode::CONFLICT, "View counter limit reached").into_response())?;
    updated.as_object_mut().expect("decoded document object")
        .insert("views".to_string(), Value::Number(next_views.into()));

    let empty_features = HashMap::new();
    let context = PolicyContext::from_verified_claims(None, &[], false, &empty_features);
    if !authorize(
        "explore_playlists",
        &id,
        Operation::Update,
        Some(&decode_document_fields(&existing)),
        Some(&updated),
        &context,
    ) {
        return Err((StatusCode::FORBIDDEN, "View update is not permitted").into_response());
    }

    // Use Firestore's atomic increment transform. Concurrent views are
    // accumulated instead of overwriting one another with stale read values.
    firestore.increment_integer_field_public(
        "explore_playlists", &id, "views", 1
    ).await.map_err(firestore_error_response)?;

    let saved = firestore.get_document_public("explore_playlists", &id).await
        .map_err(firestore_error_response)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Public playlist not found").into_response())?;
    Ok(Json(decode_document_fields(&saved)))
}

async fn delete_explore(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, Response> {
    if !valid_share_id(&id) {
        return Err((StatusCode::BAD_REQUEST, "Invalid playlist ID").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let existing = firestore.get_document_optional(token, "explore_playlists", &id).await
        .map_err(firestore_error_response)?;
    let old = existing.as_ref().map(decode_document_fields);
    if !authorize("explore_playlists", &id, Operation::Delete, old.as_ref(), None, &context) {
        return Err((StatusCode::FORBIDDEN, "Deleting this public playlist is not permitted").into_response());
    }
    if existing.is_some() {
        firestore.delete_document(token, "explore_playlists", &id).await.map_err(firestore_error_response)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ReportListQuery {
    limit: Option<usize>,
}

async fn list_reports(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ReportListQuery>,
) -> Result<Json<Vec<Value>>, Response> {
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let admins = configured_admin_uids();
    let features = HashMap::new();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, false, &features);
    if !authorize("reports", "", Operation::List, None, None, &context) {
        return Err((StatusCode::FORBIDDEN, "Only administrators can view reports").into_response());
    }
    let limit = query.limit.unwrap_or(100);
    if !(1..=100).contains(&limit) {
        return Err((StatusCode::BAD_REQUEST, "limit must be between 1 and 100").into_response());
    }
    let documents = firestore.query_collection(token, "reports", "at", true, limit).await
        .map_err(firestore_error_response)?;
    let items = documents.iter().map(|document| {
        let mut item = decode_document_fields(document);
        if let Some(object) = item.as_object_mut() {
            if let Some(name) = document.get("name").and_then(Value::as_str) {
                if let Some(id) = name.rsplit('/').next() {
                    object.insert("id".to_string(), Value::String(id.to_string()));
                }
            }
        }
        item
    }).collect();
    Ok(Json(items))
}

async fn create_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ReportWrite>,
) -> Result<Json<Value>, Response> {
    if payload.reason.trim().is_empty()
        || payload.reason.chars().count() > 200
        || payload.name.chars().count() > 80
        || payload.target.is_empty()
        || payload.target.len() > 128
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid report data").into_response());
    }
    let token = bearer_token(&headers).map_err(IntoResponse::into_response)?;
    let claims = state.token_verifier.verify(token).await.map_err(IntoResponse::into_response)?;
    let firestore = state.firestore.as_ref().ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, "Firestore is not configured").into_response()
    })?;
    let (banned, features) = load_policy_inputs(&state, token, &claims.sub).await?;
    let admins = configured_admin_uids();
    let context = PolicyContext::from_verified_claims(Some(&claims), &admins, banned, &features);
    let incoming = serde_json::json!({
        "target": payload.target,
        "name": payload.name,
        "reason": payload.reason.trim(),
        "reporter": claims.sub,
        "at": now_millis()
    });
    if !authorize("reports", "", Operation::Create, None, Some(&incoming), &context) {
        return Err((StatusCode::FORBIDDEN, "Submitting a report is not permitted").into_response());
    }
    let id = format!("r{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    let fields = incoming.as_object().expect("object payload").iter()
        .map(|(k, v)| (k.clone(), v.clone())).collect::<Map<String, Value>>();
    let encoded_fields = fields.iter()
        .map(|(key, value)| (key.clone(), encode_firestore_value(value)))
        .collect::<Map<String, Value>>();
    let saved = firestore.create_document(
        token,
        "reports",
        &id,
        &serde_json::json!({ "fields": encoded_fields }),
    ).await.map_err(firestore_error_response)?;
    Ok(Json(serde_json::json!({ "id": id, "report": decode_document_fields(&saved) })))
}

fn parse_allowed_origins(configured: Option<&str>) -> anyhow::Result<Vec<HeaderValue>> {
    let configured = configured.unwrap_or("https://xyxppt.github.io");
    let origins = configured
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(HeaderValue::try_from)
        .collect::<Result<Vec<_>, _>>()?;

    if origins.is_empty() {
        anyhow::bail!("CORS_ALLOWED_ORIGINS must contain at least one origin");
    }

    Ok(origins)
}

fn configured_allowed_origins() -> anyhow::Result<Vec<HeaderValue>> {
    parse_allowed_origins(env::var("CORS_ALLOWED_ORIGINS").ok().as_deref())
}

#[cfg(test)]
mod cors_config_tests {
    use super::*;

    #[test]
    fn defaults_to_production_github_pages_origin() {
        let origins = parse_allowed_origins(None).unwrap();
        assert_eq!(origins.len(), 1);
        assert_eq!(origins[0], "https://xyxppt.github.io");
    }

    #[test]
    fn accepts_multiple_explicit_origins() {
        let origins = parse_allowed_origins(Some(
            "https://xyxppt.github.io, http://localhost:3000",
        ))
        .unwrap();
        assert_eq!(origins.len(), 2);
        assert_eq!(origins[0], "https://xyxppt.github.io");
        assert_eq!(origins[1], "http://localhost:3000");
    }

    #[test]
    fn rejects_an_empty_origin_list() {
        assert!(parse_allowed_origins(Some(" , ")).is_err());
    }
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

    let allowed_origins = configured_allowed_origins()?;
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PUT,
            axum::http::Method::PATCH,
            axum::http::Method::DELETE,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers(Any);

    let app = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/me", get(me))
        .route("/api/v1/playlists/me", get(get_my_playlists).patch(patch_my_playlists))
        .route("/api/v1/shared/{id}", get(get_shared).put(put_shared).delete(delete_shared))
        .route("/api/v1/explore", get(list_explore))
        .route("/api/v1/explore/{id}", get(get_explore).put(put_explore).delete(delete_explore))
        .route("/api/v1/explore/{id}/view", post(increment_explore_view))
        .route("/api/v1/reports", get(list_reports).post(create_report))
        .route("/api/v1/poster/{collection}", get(list_poster_collection))
        .route("/api/v1/poster/me/{collection}", get(list_my_poster_submissions))
        .route("/api/v1/poster/favorites/me", get(list_my_favorites))
        .route("/api/v1/poster/favorites", post(create_favorite))
        .route("/api/v1/poster/movies", post(create_movie))
        .route("/api/v1/poster/bonuses", post(create_bonus))
        .route("/api/v1/poster/stock-reports", post(create_stock_report))
        .route("/api/v1/poster/cinemas", post(create_cinema))
        .route("/api/v1/poster/branches", post(create_branch))
        .route("/api/v1/poster/{collection}/{id}", patch(patch_poster_document).delete(delete_poster_document))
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
