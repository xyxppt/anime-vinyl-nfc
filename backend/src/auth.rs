use axum::{
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, env, time::Duration};
use tokio::sync::RwLock;

const FIREBASE_CERTS_URL: &str =
    "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FirebaseClaims {
    pub aud: String,
    pub auth_time: usize,
    pub exp: usize,
    pub iat: usize,
    pub iss: String,
    pub sub: String,
    pub user_id: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
}

#[derive(Debug)]
pub enum AuthError {
    MissingToken,
    InvalidToken,
    VerificationUnavailable,
    MissingProjectConfiguration,
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::MissingToken => (StatusCode::UNAUTHORIZED, "Missing bearer token"),
            Self::InvalidToken => (StatusCode::UNAUTHORIZED, "Invalid Firebase ID token"),
            Self::VerificationUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Token verification temporarily unavailable",
            ),
            Self::MissingProjectConfiguration => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Firebase project is not configured",
            ),
        };
        (status, message).into_response()
    }
}

#[derive(Default)]
struct CertCache {
    keys: HashMap<String, String>,
    expires_at: Option<tokio::time::Instant>,
}

pub struct FirebaseTokenVerifier {
    client: reqwest::Client,
    cache: RwLock<CertCache>,
}

impl FirebaseTokenVerifier {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
            cache: RwLock::new(CertCache::default()),
        }
    }

    async fn public_keys(&self) -> Result<HashMap<String, String>, AuthError> {
        {
            let cache = self.cache.read().await;
            if cache
                .expires_at
                .is_some_and(|deadline| deadline > tokio::time::Instant::now())
                && !cache.keys.is_empty()
            {
                return Ok(cache.keys.clone());
            }
        }

        let response = self
            .client
            .get(FIREBASE_CERTS_URL)
            .send()
            .await
            .map_err(|_| AuthError::VerificationUnavailable)?;
        if !response.status().is_success() {
            return Err(AuthError::VerificationUnavailable);
        }

        let ttl = response
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.split(',').find_map(|part| {
                    part.trim()
                        .strip_prefix("max-age=")
                        .and_then(|n| n.parse::<u64>().ok())
                })
            })
            .unwrap_or(300)
            .clamp(60, 3600);

        let keys = response
            .json::<HashMap<String, String>>()
            .await
            .map_err(|_| AuthError::VerificationUnavailable)?;
        if keys.is_empty() {
            return Err(AuthError::VerificationUnavailable);
        }

        let mut cache = self.cache.write().await;
        cache.keys = keys.clone();
        cache.expires_at = Some(tokio::time::Instant::now() + Duration::from_secs(ttl));
        Ok(keys)
    }

    pub async fn verify(&self, token: &str) -> Result<FirebaseClaims, AuthError> {
        let project_id =
            env::var("FIREBASE_PROJECT_ID").map_err(|_| AuthError::MissingProjectConfiguration)?;
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }
        let kid = header.kid.ok_or(AuthError::InvalidToken)?;
        let keys = self.public_keys().await?;
        let pem = keys.get(&kid).ok_or(AuthError::InvalidToken)?;
        let key = DecodingKey::from_rsa_pem(pem.as_bytes())
            .map_err(|_| AuthError::VerificationUnavailable)?;

        let issuer = format!("https://securetoken.google.com/{project_id}");
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[project_id.as_str()]);
        validation.set_issuer(&[issuer.as_str()]);
        validation.leeway = 60;

        let data = decode::<FirebaseClaims>(token, &key, &validation)
            .map_err(|_| AuthError::InvalidToken)?;
        if data.claims.sub.is_empty()
            || data.claims.sub.len() > 128
            || data
                .claims
                .user_id
                .as_deref()
                .is_some_and(|uid| uid != data.claims.sub)
        {
            return Err(AuthError::InvalidToken);
        }
        Ok(data.claims)
    }
}

pub fn bearer_token(headers: &HeaderMap) -> Result<&str, AuthError> {
    let value = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(AuthError::MissingToken)?;
    let (scheme, token) = value.split_once(' ').ok_or(AuthError::MissingToken)?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.trim().is_empty() {
        return Err(AuthError::MissingToken);
    }
    Ok(token.trim())
}

/// Read the administrator allowlist from server-side configuration.
pub fn configured_admin_uids() -> Vec<String> {
    env::var("ADMIN_UIDS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Check an identity against the server-side administrator allowlist.
pub fn is_admin(uid: &str) -> bool {
    configured_admin_uids().iter().any(|configured| configured == uid)
}

#[cfg(test)]
mod tests {
    use super::{AuthError, bearer_token};
    use axum::http::{HeaderMap, HeaderValue, header::AUTHORIZATION};

    #[test]
    fn rejects_missing_authorization_header() {
        let headers = HeaderMap::new();

        assert!(matches!(
            bearer_token(&headers),
            Err(AuthError::MissingToken)
        ));
    }

    #[test]
    fn rejects_non_bearer_authorization_scheme() {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Basic abc123"));

        assert!(matches!(
            bearer_token(&headers),
            Err(AuthError::MissingToken)
        ));
    }

    #[test]
    fn rejects_empty_bearer_token() {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer   "));

        assert!(matches!(
            bearer_token(&headers),
            Err(AuthError::MissingToken)
        ));
    }

    #[test]
    fn accepts_bearer_scheme_case_insensitively() {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("bEaReR test-firebase-token"),
        );

        assert_eq!(
            bearer_token(&headers).expect("valid bearer token should be parsed"),
            "test-firebase-token"
        );
    }

    #[test]
    fn trims_whitespace_around_bearer_token() {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer   test-firebase-token   "),
        );

        assert_eq!(
            bearer_token(&headers).expect("valid bearer token should be parsed"),
            "test-firebase-token"
        );
    }
}
