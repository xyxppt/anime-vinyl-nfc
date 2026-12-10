use reqwest::{Client, StatusCode, Url};
use serde_json::Value;
use std::{env, fmt};

const FIRESTORE_API_BASE: &str = "https://firestore.googleapis.com/v1";

#[derive(Debug)]
pub enum FirestoreError {
    MissingProjectConfiguration,
    InvalidPath,
    Request(reqwest::Error),
    Http { status: StatusCode, body: String },
}

impl fmt::Display for FirestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingProjectConfiguration => write!(f, "Firebase project is not configured"),
            Self::InvalidPath => write!(f, "Invalid Firestore document path"),
            Self::Request(_) => write!(f, "Firestore request failed"),
            Self::Http { status, .. } => {
                write!(f, "Firestore returned HTTP {}", status.as_u16())
            }
        }
    }
}

impl std::error::Error for FirestoreError {}

/// Firestore REST transport.
///
/// Every request uses the caller's Firebase ID token, not a service-account
/// credential. Firestore therefore evaluates the existing Security Rules.
pub struct FirestoreRestClient {
    client: Client,
    project_id: String,
    api_base: Url,
}

impl FirestoreRestClient {
    pub fn from_env() -> Result<Self, FirestoreError> {
        let project_id = env::var("FIREBASE_PROJECT_ID")
            .map_err(|_| FirestoreError::MissingProjectConfiguration)?;
        Self::new(project_id)
    }

    pub fn new(project_id: String) -> Result<Self, FirestoreError> {
        if project_id.is_empty()
            || !project_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(FirestoreError::InvalidPath);
        }

        Self::with_api_base(project_id, FIRESTORE_API_BASE)
    }

    fn with_api_base(project_id: String, api_base: &str) -> Result<Self, FirestoreError> {
        if project_id.is_empty()
            || !project_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(FirestoreError::InvalidPath);
        }
        let parsed = Url::parse(api_base).map_err(|_| FirestoreError::InvalidPath)?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(FirestoreError::InvalidPath);
        }
        Ok(Self {
            client: Client::new(),
            project_id,
            api_base: parsed,
        })
    }

    fn collection_url(&self, collection: &str) -> Result<String, FirestoreError> {
        if !valid_path_segment(collection) {
            return Err(FirestoreError::InvalidPath);
        }

        Ok(format!(
            "{}/projects/{}/databases/(default)/documents/{}",
            self.api_base.as_str().trim_end_matches('/'), self.project_id, collection
        ))
    }

    fn document_url(&self, collection: &str, document_id: &str) -> Result<String, FirestoreError> {
        if !valid_path_segment(document_id) {
            return Err(FirestoreError::InvalidPath);
        }

        Ok(format!(
            "{}/{}",
            self.collection_url(collection)?,
            document_id
        ))
    }

    /// Reads one document on behalf of the authenticated Firebase user.
    pub async fn get_document_optional(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
    ) -> Result<Option<Value>, FirestoreError> {
        match self.get_document(firebase_id_token, collection, document_id).await {
            Ok(document) => Ok(Some(document)),
            Err(FirestoreError::Http {
                status: StatusCode::NOT_FOUND,
                ..
            }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn get_document(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
    ) -> Result<Value, FirestoreError> {
        self.get_document_with_optional_token(Some(firebase_id_token), collection, document_id).await
    }

    /// Reads a document using public Firestore Rules without requiring sign-in.
    pub async fn get_document_public(
        &self,
        collection: &str,
        document_id: &str,
    ) -> Result<Option<Value>, FirestoreError> {
        match self.get_document_with_optional_token(None, collection, document_id).await {
            Ok(document) => Ok(Some(document)),
            Err(FirestoreError::Http { status: StatusCode::NOT_FOUND, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn get_document_with_optional_token(
        &self,
        firebase_id_token: Option<&str>,
        collection: &str,
        document_id: &str,
    ) -> Result<Value, FirestoreError> {
        let url = self.document_url(collection, document_id)?;
        let mut request = self.client.get(url);
        if let Some(token) = firebase_id_token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(FirestoreError::Request)?;
        decode_json_response(response).await
    }

    /// Runs a public, bounded query against a collection.
    /// Firestore Security Rules still evaluate the list operation.
    pub async fn query_collection_public(
        &self,
        collection: &str,
        order_by: &str,
        descending: bool,
        limit: usize,
    ) -> Result<Vec<Value>, FirestoreError> {
        self.query_collection_with_filter(None, collection, order_by, descending, limit, None, None).await
    }

    pub async fn query_collection(
        &self,
        firebase_id_token: &str,
        collection: &str,
        order_by: &str,
        descending: bool,
        limit: usize,
    ) -> Result<Vec<Value>, FirestoreError> {
        self.query_collection_with_filter(Some(firebase_id_token), collection, order_by, descending, limit, None, None).await
    }

    pub async fn query_collection_equal(
        &self,
        firebase_id_token: &str,
        collection: &str,
        field: &str,
        value: &str,
        limit: usize,
    ) -> Result<Vec<Value>, FirestoreError> {
        self.query_collection_with_filter(
            Some(firebase_id_token), collection, "__name__", true, limit,
            Some((field, serde_json::json!({ "stringValue": value }))), None,
        ).await
    }

    pub async fn query_collection_public_page(
        &self, collection: &str, limit: usize, start_after: Option<&str>,
    ) -> Result<Vec<Value>, FirestoreError> {
        self.query_collection_with_filter(None, collection, "__name__", false, limit, None, start_after).await
    }

    pub async fn query_collection_equal_page(
        &self, firebase_id_token: &str, collection: &str, field: &str,
        value: &str, limit: usize, start_after: Option<&str>,
    ) -> Result<Vec<Value>, FirestoreError> {
        self.query_collection_with_filter(
            Some(firebase_id_token), collection, "__name__", true, limit,
            Some((field, serde_json::json!({ "stringValue": value }))), start_after,
        ).await
    }

    async fn query_collection_with_filter(
        &self,
        firebase_id_token: Option<&str>,
        collection: &str,
        order_by: &str,
        descending: bool,
        limit: usize,
        equality_filter: Option<(&str, Value)>,
        start_after: Option<&str>,
    ) -> Result<Vec<Value>, FirestoreError> {
        if !valid_path_segment(collection)
            || !(order_by == "__name__" || valid_field_path(order_by))
            || !(1..=1000).contains(&limit)
            || equality_filter.as_ref().is_some_and(|(field, _)| !valid_field_path(field))
            || start_after.is_some_and(|cursor| !valid_path_segment(cursor))
        {
            return Err(FirestoreError::InvalidPath);
        }
        let url = format!(
            "{}/projects/{}/databases/(default)/documents:runQuery",
            self.api_base.as_str().trim_end_matches('/'), self.project_id
        );
        let direction = if descending { "DESCENDING" } else { "ASCENDING" };
        let mut structured_query = serde_json::json!({
            "from": [{ "collectionId": collection }],
            "orderBy": [{ "field": { "fieldPath": order_by }, "direction": direction }],
            "limit": limit
        });
        if let Some((field, value)) = equality_filter {
            structured_query["where"] = serde_json::json!({
                "fieldFilter": {
                    "field": { "fieldPath": field },
                    "op": "EQUAL",
                    "value": value
                }
            });
        }
        if let Some(cursor) = start_after {
            let document_name = format!("projects/{}/databases/(default)/documents/{}/{}", self.project_id, collection, cursor);
            structured_query["startAt"] = serde_json::json!({
                "values": [{ "referenceValue": document_name }],
                "before": false
            });
        }
        let body = serde_json::json!({ "structuredQuery": structured_query });
        let mut request = self.client.post(url).json(&body);
        if let Some(token) = firebase_id_token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(FirestoreError::Request)?;
        let result = decode_json_response(response).await?;
        let rows = result.as_array().ok_or(FirestoreError::InvalidPath)?;
        Ok(rows.iter().filter_map(|row| row.get("document").cloned()).collect())
    }

    /// Creates a document with a caller-supplied ID.
    ///
    /// The payload must use Firestore REST's document representation
    /// (for example, { "fields": { "title": { "stringValue": "..." } } }).
    /// Authorization is enforced by Firestore Security Rules using the
    /// forwarded end-user ID token.
    pub async fn create_document(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
        document: &Value,
    ) -> Result<Value, FirestoreError> {
        let mut url = Url::parse(&self.collection_url(collection)?)
            .map_err(|_| FirestoreError::InvalidPath)?;
        if !valid_path_segment(document_id) {
            return Err(FirestoreError::InvalidPath);
        }
        url.query_pairs_mut().append_pair("documentId", document_id);

        let response = self
            .client
            .post(url)
            .bearer_auth(firebase_id_token)
            .json(document)
            .send()
            .await
            .map_err(FirestoreError::Request)?;

        decode_json_response(response).await
    }

    /// Replaces a document's fields using PATCH without an update mask.
    /// Callers must provide the complete desired Firestore document body.
    /// Firestore Security Rules still evaluate the resulting write.
    pub async fn replace_document(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
        document: &Value,
    ) -> Result<Value, FirestoreError> {
        let url = self.document_url(collection, document_id)?;
        let response = self
            .client
            .patch(url)
            .bearer_auth(firebase_id_token)
            .json(document)
            .send()
            .await
            .map_err(FirestoreError::Request)?;

        decode_json_response(response).await
    }

    /// Creates a document or updates only the named top-level fields.
    /// Firestore update masks preserve every field not included in `fields`.
    pub async fn merge_document_fields(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Value, FirestoreError> {
        if fields.is_empty() || fields.keys().any(|key| !valid_field_path(key)) {
            return Err(FirestoreError::InvalidPath);
        }

        let encoded_fields = fields
            .iter()
            .map(|(key, value)| (key.clone(), encode_firestore_value(value)))
            .collect::<serde_json::Map<String, Value>>();
        let document = serde_json::json!({ "fields": encoded_fields });

        match self
            .get_document_optional(firebase_id_token, collection, document_id)
            .await?
        {
            Some(_) => {
                self.patch_document_fields(
                    firebase_id_token,
                    collection,
                    document_id,
                    &encoded_fields,
                )
                .await
            }
            None => match self
                .create_document(firebase_id_token, collection, document_id, &document)
                .await
            {
                Ok(created) => Ok(created),
                // Another request may have created the document after our GET.
                Err(FirestoreError::Http {
                    status: StatusCode::CONFLICT,
                    ..
                }) => {
                    self.patch_document_fields(
                        firebase_id_token,
                        collection,
                        document_id,
                        &encoded_fields,
                    )
                    .await
                }
                Err(error) => Err(error),
            },
        }
    }

    pub async fn patch_document_fields(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Value, FirestoreError> {
        self.patch_document_fields_optional_token(
            Some(firebase_id_token), collection, document_id, fields
        ).await
    }

    /// Updates selected fields under public Firestore Rules without sign-in.
    pub async fn patch_document_fields_public(
        &self,
        collection: &str,
        document_id: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Value, FirestoreError> {
        self.patch_document_fields_optional_token(None, collection, document_id, fields).await
    }

    async fn patch_document_fields_optional_token(
        &self,
        firebase_id_token: Option<&str>,
        collection: &str,
        document_id: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Value, FirestoreError> {
        if fields.is_empty() || fields.keys().any(|key| !valid_field_path(key)) {
            return Err(FirestoreError::InvalidPath);
        }
        let mut url = Url::parse(&self.document_url(collection, document_id)?)
            .map_err(|_| FirestoreError::InvalidPath)?;
        {
            let mut query = url.query_pairs_mut();
            for key in fields.keys() {
                query.append_pair("updateMask.fieldPaths", key);
            }
        }

        let mut request = self.client.patch(url);
        if let Some(token) = firebase_id_token {
            request = request.bearer_auth(token);
        }
        let response = request
            .json(&serde_json::json!({ "fields": fields }))
            .send()
            .await
            .map_err(FirestoreError::Request)?;

        decode_json_response(response).await
    }

    /// Atomically increments an integer field using a public Firestore commit.
    /// Firestore Security Rules evaluate the resulting document on the write.
    pub async fn increment_integer_field_public(
        &self,
        collection: &str,
        document_id: &str,
        field: &str,
        amount: i64,
    ) -> Result<(), FirestoreError> {
        if !valid_field_path(field) || amount <= 0 {
            return Err(FirestoreError::InvalidPath);
        }
        let document_name = format!(
            "projects/{}/databases/(default)/documents/{}/{}",
            self.project_id, collection, document_id
        );
        if !valid_path_segment(collection) || !valid_path_segment(document_id) {
            return Err(FirestoreError::InvalidPath);
        }
        let url = format!(
            "{}/projects/{}/databases/(default)/documents:commit",
            self.api_base.as_str().trim_end_matches('/'), self.project_id
        );
        let body = serde_json::json!({
            "writes": [{
                "transform": {
                    "document": document_name,
                    "fieldTransforms": [{
                        "fieldPath": field,
                        "increment": { "integerValue": amount.to_string() }
                    }]
                }
            }]
        });
        let response = self.client.post(url).json(&body).send().await
            .map_err(FirestoreError::Request)?;
        decode_json_response(response).await?;
        Ok(())
    }

    pub async fn delete_document(
        &self,
        firebase_id_token: &str,
        collection: &str,
        document_id: &str,
    ) -> Result<(), FirestoreError> {
        let url = self.document_url(collection, document_id)?;
        let response = self
            .client
            .delete(url)
            .bearer_auth(firebase_id_token)
            .send()
            .await
            .map_err(FirestoreError::Request)?;

        let status = response.status();
        if status.is_success() {
            return Ok(());
        }

        let body = response.text().await.unwrap_or_default();
        Err(FirestoreError::Http { status, body })
    }
}

async fn decode_json_response(response: reqwest::Response) -> Result<Value, FirestoreError> {
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(FirestoreError::Http { status, body });
    }

    response
        .json::<Value>()
        .await
        .map_err(FirestoreError::Request)
}

/// Interpret the Firestore REST representation of users/{uid}.
/// Only the exact "banned" status blocks the account, matching the supplied rules.
pub fn user_is_banned(document: Option<&Value>) -> bool {
    document
        .and_then(|value| value.get("fields"))
        .and_then(|fields| fields.get("status"))
        .and_then(|status| status.get("stringValue"))
        .and_then(Value::as_str)
        == Some("banned")
}

/// Convert config/features into the policy map. A missing or malformed
/// enabled field defaults to true, matching featureOn() in firestore.rules.
pub fn parse_feature_flags(document: Option<&Value>) -> std::collections::HashMap<String, bool> {
    let mut flags = std::collections::HashMap::new();
    let Some(fields) = document
        .and_then(|value| value.get("fields"))
        .and_then(Value::as_object)
    else {
        return flags;
    };

    for (key, feature) in fields {
        let explicitly_disabled = feature
            .get("mapValue")
            .and_then(|map| map.get("fields"))
            .and_then(|nested| nested.get("enabled"))
            .and_then(|enabled| enabled.get("booleanValue"))
            .and_then(Value::as_bool)
            == Some(false);
        flags.insert(key.clone(), !explicitly_disabled);
    }
    flags
}

/// Encode ordinary JSON values into Firestore REST Value objects.
pub fn encode_firestore_value(value: &Value) -> Value {
    match value {
        Value::Null => serde_json::json!({ "nullValue": "NULL_VALUE" }),
        Value::Bool(value) => serde_json::json!({ "booleanValue": value }),
        Value::Number(value) if value.is_i64() || value.is_u64() => {
            serde_json::json!({ "integerValue": value.to_string() })
        }
        Value::Number(value) => serde_json::json!({ "doubleValue": value.as_f64().unwrap_or_default() }),
        Value::String(value) => serde_json::json!({ "stringValue": value }),
        Value::Array(values) => serde_json::json!({
            "arrayValue": { "values": values.iter().map(encode_firestore_value).collect::<Vec<_>>() }
        }),
        Value::Object(fields) => serde_json::json!({
            "mapValue": {
                "fields": fields.iter().map(|(key, value)| (key.clone(), encode_firestore_value(value)))
                    .collect::<serde_json::Map<String, Value>>()
            }
        }),
    }
}

/// Decode a Firestore REST Value object into ordinary JSON.
pub fn decode_firestore_value(value: &Value) -> Value {
    if value.get("nullValue").is_some() {
        return Value::Null;
    }
    if let Some(value) = value.get("booleanValue").and_then(Value::as_bool) {
        return Value::Bool(value);
    }
    if let Some(value) = value.get("integerValue").and_then(Value::as_str) {
        return value.parse::<i64>().map(|n| Value::Number(n.into())).unwrap_or(Value::Null);
    }
    if let Some(value) = value.get("doubleValue").and_then(Value::as_f64) {
        return serde_json::Number::from_f64(value).map(Value::Number).unwrap_or(Value::Null);
    }
    if let Some(value) = value.get("stringValue").and_then(Value::as_str) {
        return Value::String(value.to_string());
    }
    if let Some(values) = value.get("arrayValue").and_then(|v| v.get("values")).and_then(Value::as_array) {
        return Value::Array(values.iter().map(decode_firestore_value).collect());
    }
    if let Some(fields) = value.get("mapValue").and_then(|v| v.get("fields")).and_then(Value::as_object) {
        return Value::Object(fields.iter().map(|(key, value)| (key.clone(), decode_firestore_value(value)))
            .collect());
    }
    Value::Null
}

pub fn decode_document_fields(document: &Value) -> Value {
    document
        .get("fields")
        .and_then(Value::as_object)
        .map(|fields| Value::Object(fields.iter().map(|(key, value)| {
            (key.clone(), decode_firestore_value(value))
        }).collect()))
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}

pub fn decode_document_field(document: Option<&Value>, field: &str) -> Value {
    document
        .and_then(|document| document.get("fields"))
        .and_then(|fields| fields.get(field))
        .map(decode_firestore_value)
        .unwrap_or(Value::Null)
}

fn valid_field_path(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn valid_path_segment(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::{
        FirestoreError, FirestoreRestClient, parse_feature_flags, user_is_banned,
        valid_path_segment,
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
    use tokio::net::TcpListener;

    #[test]
    fn firestore_values_round_trip_nested_playlist_data() {
        use super::{decode_firestore_value, encode_firestore_value};
        let value = json!({
            "name": "我的歌單",
            "songs": [{"title": "Song", "videoId": "abcdefghijk"}],
            "history": [],
            "enabled": true,
            "count": 12
        });
        assert_eq!(decode_firestore_value(&encode_firestore_value(&value)), value);
    }

    #[test]
    fn decodes_missing_document_fields_as_null() {
        use super::decode_document_field;
        assert_eq!(decode_document_field(None, "playlists"), serde_json::Value::Null);
    }

    #[test]
    fn reads_banned_status_from_firestore_rest_document() {
        assert!(user_is_banned(Some(&json!({
            "fields": { "status": { "stringValue": "banned" } }
        }))));
        assert!(!user_is_banned(Some(&json!({
            "fields": { "status": { "stringValue": "active" } }
        }))));
        assert!(!user_is_banned(None));
    }

    #[test]
    fn feature_flags_default_to_enabled_unless_explicitly_false() {
        let document = json!({
            "fields": {
                "sync": { "mapValue": { "fields": {
                    "enabled": { "booleanValue": false }
                }}},
                "share": { "mapValue": { "fields": {
                    "enabled": { "booleanValue": true }
                }}},
                "poster": { "mapValue": { "fields": {} }}
            }
        });
        let flags = parse_feature_flags(Some(&document));

        assert_eq!(flags.get("sync"), Some(&false));
        assert_eq!(flags.get("share"), Some(&true));
        assert_eq!(flags.get("poster"), Some(&true));
        assert!(parse_feature_flags(None).is_empty());
    }

    #[test]
    fn accepts_expected_project_id_format() {
        assert!(FirestoreRestClient::new("musicddjason".to_string()).is_ok());
    }

    #[test]
    fn rejects_invalid_project_id() {
        assert!(matches!(
            FirestoreRestClient::new("project/name".to_string()),
            Err(FirestoreError::InvalidPath)
        ));
    }

    #[test]
    fn accepts_safe_document_path_segments() {
        assert!(valid_path_segment("playlists"));
        assert!(valid_path_segment("CHcuRjAB6eWdmIiV9QGH209mSa93"));
        assert!(valid_path_segment("abc_123-xyz"));
    }

    #[test]
    fn rejects_empty_or_path_injection_segments() {
        assert!(!valid_path_segment(""));
        assert!(!valid_path_segment("../users"));
        assert!(!valid_path_segment("a/b"));
        assert!(!valid_path_segment("a?x=y"));
    }

    #[test]
    fn builds_firestore_document_url() {
        let client =
            FirestoreRestClient::new("musicddjason".to_string()).expect("valid project id");
        let url = client
            .document_url("playlists", "user123")
            .expect("valid document path");

        assert_eq!(
            url,
            "https://firestore.googleapis.com/v1/projects/musicddjason/databases/(default)/documents/playlists/user123"
        );
    }

    #[tokio::test]
    async fn equality_query_forwards_the_callers_token_and_filter_to_firestore() {
        type Captured = Arc<Mutex<Option<(Option<String>, serde_json::Value)>>>;
        async fn capture(
            State(captured): State<Captured>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            let authorization = headers.get("authorization")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            *captured.lock().expect("capture mutex") = Some((authorization, body));
            Json(json!([{
                "document": {
                    "name": "projects/test-project/databases/(default)/documents/favorites/fav-1",
                    "fields": { "uid": { "stringValue": "user-123" } }
                }
            }]))
        }

        let captured: Captured = Arc::new(Mutex::new(None));
        let app = Router::new()
            .route(
                "/v1/projects/test-project/databases/(default)/documents:runQuery",
                post(capture),
            )
            .with_state(captured.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock server");
        let address = listener.local_addr().expect("mock server address");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("mock server");
        });

        let client = FirestoreRestClient::with_api_base(
            "test-project".to_string(),
            &format!("http://{address}/v1"),
        ).expect("mock Firestore client");
        let documents = client.query_collection_equal_page(
            "caller-firebase-id-token",
            "favorites",
            "uid",
            "user-123",
            25,
            None,
        ).await.expect("query should succeed");

        assert_eq!(documents.len(), 1);
        let captured_request = captured
            .lock()
            .expect("capture mutex")
            .clone()
            .expect("mock Firestore request should be captured");
        assert_eq!(
            captured_request.0.as_deref(),
            Some("Bearer caller-firebase-id-token")
        );
        let body = &captured_request.1;
        assert_eq!(body["structuredQuery"]["from"][0]["collectionId"], "favorites");
        assert_eq!(body["structuredQuery"]["where"]["fieldFilter"]["field"]["fieldPath"], "uid");
        assert_eq!(body["structuredQuery"]["where"]["fieldFilter"]["value"]["stringValue"], "user-123");
        assert_eq!(body["structuredQuery"]["limit"], 25);
    }

    #[test]
    fn rejects_invalid_collection_or_document_ids_for_all_write_routes() {
        let client =
            FirestoreRestClient::new("musicddjason".to_string()).expect("valid project id");
        assert!(client.collection_url("../users").is_err());
        assert!(client.document_url("playlists", "user/other").is_err());
    }
}
