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

        Ok(Self {
            client: Client::new(),
            project_id,
        })
    }

    fn collection_url(&self, collection: &str) -> Result<String, FirestoreError> {
        if !valid_path_segment(collection) {
            return Err(FirestoreError::InvalidPath);
        }

        Ok(format!(
            "{FIRESTORE_API_BASE}/projects/{}/databases/(default)/documents/{}",
            self.project_id, collection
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
        let url = self.document_url(collection, document_id)?;
        let response = self
            .client
            .get(url)
            .bearer_auth(firebase_id_token)
            .send()
            .await
            .map_err(FirestoreError::Request)?;

        decode_json_response(response).await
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

    #[test]
    fn rejects_invalid_collection_or_document_ids_for_all_write_routes() {
        let client =
            FirestoreRestClient::new("musicddjason".to_string()).expect("valid project id");
        assert!(client.collection_url("../users").is_err());
        assert!(client.document_url("playlists", "user/other").is_err());
    }
}
