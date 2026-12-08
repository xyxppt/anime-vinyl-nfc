use reqwest::{Client, StatusCode};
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
            Self::MissingProjectConfiguration => {
                write!(f, "Firebase project is not configured")
            }
            Self::InvalidPath => write!(f, "Invalid Firestore document path"),
            Self::Request(_) => write!(f, "Firestore request failed"),
            Self::Http { status, .. } => {
                write!(f, "Firestore returned HTTP {}", status.as_u16())
            }
        }
    }
}

impl std::error::Error for FirestoreError {}

/// A minimal Firestore REST transport.
///
/// Requests use the caller's Firebase Authentication ID token, not a service
/// account token. Firestore therefore evaluates the existing Security Rules.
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

    fn document_url(&self, collection: &str, document_id: &str) -> Result<String, FirestoreError> {
        if !valid_path_segment(collection) || !valid_path_segment(document_id) {
            return Err(FirestoreError::InvalidPath);
        }

        Ok(format!(
            "{FIRESTORE_API_BASE}/projects/{}/databases/(default)/documents/{}/{}",
            self.project_id, collection, document_id
        ))
    }

    /// Reads one document on behalf of the authenticated Firebase user.
    /// The token is forwarded only to Google's Firestore API.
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
}

fn valid_path_segment(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::{FirestoreError, FirestoreRestClient, valid_path_segment};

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
}
