use crate::auth::FirebaseClaims;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Mirrors the identity and feature-flag inputs used by firestore.rules.
/// A missing feature flag defaults to enabled, matching featureOn().
#[derive(Debug, Clone, Copy)]
pub struct PolicyContext<'a> {
    uid: Option<&'a str>,
    admin: bool,
    banned: bool,
    features: &'a HashMap<String, bool>,
}

impl<'a> PolicyContext<'a> {
    /// Build authorization context from a Firebase ID token that has already
    /// passed signature and claim verification. Admin status is derived only
    /// from the server-configured UID allowlist, never from request data.
    pub fn from_verified_claims(
        claims: Option<&'a FirebaseClaims>,
        admin_uids: &[String],
        banned: bool,
        features: &'a HashMap<String, bool>,
    ) -> Self {
        let uid = claims.map(|verified| verified.sub.as_str());
        let admin = uid.is_some_and(|uid| admin_uids.iter().any(|configured| configured == uid));

        Self {
            uid,
            admin,
            banned,
            features,
        }
    }
    fn signed_in(&self) -> bool {
        self.uid.is_some()
    }

    pub fn is_admin(&self) -> bool {
        self.signed_in() && self.admin
    }

    pub fn is_banned(&self) -> bool {
        self.banned
    }

    pub fn feature_enabled(&self, key: &str) -> bool {
        self.feature_on(key)
    }

    fn feature_on(&self, key: &str) -> bool {
        self.features.get(key).copied().unwrap_or(true)
    }

    fn owns(&self, value: Option<&Value>, field: &str) -> bool {
        match (self.uid, value.and_then(|doc| doc.get(field)).and_then(Value::as_str)) {
            (Some(uid), Some(owner)) => uid == owner,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Get,
    List,
    Create,
    Update,
    Delete,
}

/// Evaluate one document operation using the rules supplied for Anime Vinyl.
/// For list queries, callers must still ensure Firestore can prove that every
/// possible result satisfies the corresponding rule; this function models the
/// collection-level list permission only.
pub fn authorize(
    collection: &str,
    document_id: &str,
    operation: Operation,
    existing: Option<&Value>,
    incoming: Option<&Value>,
    context: &PolicyContext<'_>,
) -> bool {
    match collection {
        "config" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create | Operation::Update | Operation::Delete => context.is_admin(),
        },
        "playlists" => match operation {
            Operation::Get | Operation::List => {
                context.uid.is_some_and(|uid| uid == document_id)
            }
            Operation::Create | Operation::Update => {
                context.uid.is_some_and(|uid| uid == document_id)
                    && (context.is_admin() || context.feature_on("sync"))
            }
            Operation::Delete => context.uid.is_some_and(|uid| uid == document_id),
        },
        "shared" => match operation {
            Operation::Get => true,
            Operation::List => context.is_admin(),
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && context.owns(incoming, "owner")
                    && (context.is_admin() || context.feature_on("share"))
            }
            Operation::Update => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "owner")
                        && same_field(existing, incoming, "owner")
                        && context.feature_on("share"))
            }
            Operation::Delete => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "owner"))
            }
        },
        "explore_playlists" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && context.owns(incoming, "ownerUid")
                    && valid_explore(incoming)
                    && (context.is_admin() || context.feature_on("explore"))
            }
            Operation::Update => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "ownerUid")
                        && same_field(existing, incoming, "ownerUid")
                        && valid_explore(incoming)
                        && context.feature_on("explore"))
                    || views_incremented_by_one(existing, incoming)
            }
            Operation::Delete => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "ownerUid"))
            }
        },
        "reports" => match operation {
            Operation::Get | Operation::List => context.is_admin(),
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && valid_report(incoming, context.uid)
            }
            Operation::Update | Operation::Delete => context.is_admin(),
        },
        "movies" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && valid_movie_create(incoming, context)
            }
            Operation::Update => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "createdBy")
                        && same_field(existing, incoming, "createdBy")
                        && same_field(existing, incoming, "status"))
            }
            Operation::Delete => {
                context.is_admin()
                    || (context.signed_in() && context.owns(existing, "createdBy"))
            }
        },
        "bonuses" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && valid_bonus_create(incoming, context)
            }
            Operation::Update => {
                context.is_admin()
                    || (context.signed_in()
                        && !context.banned
                        && context.owns(existing, "createdBy")
                        && same_field(existing, incoming, "createdBy")
                        && same_field(existing, incoming, "status"))
            }
            Operation::Delete => {
                context.is_admin()
                    || (context.signed_in() && context.owns(existing, "createdBy"))
            }
        },
        "cinemas" | "branches" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create | Operation::Update | Operation::Delete => context.is_admin(),
        },
        "stock_reports" => match operation {
            Operation::Get | Operation::List => true,
            Operation::Create => {
                context.signed_in()
                    && !context.banned
                    && valid_stock_report_create(incoming, context)
            }
            Operation::Update => context.is_admin(),
            Operation::Delete => {
                context.is_admin()
                    || (context.signed_in() && context.owns(existing, "reporterUid"))
            }
        },
        "favorites" => match operation {
            Operation::Get | Operation::List => {
                context.owns(existing, "uid")
            }
            Operation::Create => {
                context.signed_in() && context.owns(incoming, "uid")
            }
            // The original rules check the existing document owner only;
            // they do not require the updated uid field to remain unchanged.
            Operation::Update | Operation::Delete => {
                context.signed_in() && context.owns(existing, "uid")
            }
        },
        "users" => match operation {
            Operation::Get | Operation::List => {
                context.is_admin() || context.uid.is_some_and(|uid| uid == document_id)
            }
            Operation::Update => context.is_admin(),
            Operation::Create | Operation::Delete => false,
        },
        _ => false,
    }
}

fn same_field(existing: Option<&Value>, incoming: Option<&Value>, field: &str) -> bool {
    match (
        existing.and_then(|doc| doc.get(field)),
        incoming.and_then(|doc| doc.get(field)),
    ) {
        (Some(old), Some(new)) => old == new,
        _ => false,
    }
}

fn map_string_len_at_most(document: &Map<String, Value>, field: &str, max: usize) -> bool {
    document
        .get(field)
        .and_then(Value::as_str)
        .is_some_and(|value| value.chars().count() <= max)
}

fn valid_explore(document: Option<&Value>) -> bool {
    let Some(document) = document.and_then(Value::as_object) else {
        return false;
    };

    optional_string_limit(document, "name", 200)
        && optional_string_limit(document, "ownerName", 20)
        && optional_list_limit(document, "songs", 500)
}

fn optional_string_limit(document: &Map<String, Value>, key: &str, max: usize) -> bool {
    match document.get(key) {
        None => true,
        Some(Value::String(value)) => value.chars().count() <= max,
        Some(_) => false,
    }
}

fn optional_list_limit(document: &Map<String, Value>, key: &str, max: usize) -> bool {
    match document.get(key) {
        None => true,
        Some(Value::Array(values)) => values.len() <= max,
        Some(_) => false,
    }
}

fn views_incremented_by_one(existing: Option<&Value>, incoming: Option<&Value>) -> bool {
    let (Some(old), Some(new)) = (
        existing.and_then(Value::as_object),
        incoming.and_then(Value::as_object),
    ) else {
        return false;
    };

    let changed: Vec<&str> = old
        .keys()
        .chain(new.keys())
        .filter(|key| old.get(*key) != new.get(*key))
        .map(String::as_str)
        .collect();
    if changed.iter().any(|key| *key != "views") {
        return false;
    }

    let old_views = match old.get("views") {
        None => 0,
        Some(value) => {
            let Some(value) = value.as_i64() else {
                return false;
            };
            value
        }
    };
    let Some(new_views) = new.get("views").and_then(Value::as_i64) else {
        return false;
    };
    old_views.checked_add(1) == Some(new_views)
}

fn valid_report(document: Option<&Value>, uid: Option<&str>) -> bool {
    let Some(document) = document.and_then(Value::as_object) else {
        return false;
    };
    let allowed = ["target", "name", "reason", "reporter", "at"];
    document.keys().all(|key| allowed.contains(&key.as_str()))
        && uid.is_some_and(|uid| document.get("reporter").and_then(Value::as_str) == Some(uid))
        && map_string_len_at_most(document, "reason", 200)
        && map_string_len_at_most(document, "name", 80)
}

fn valid_movie_create(document: Option<&Value>, context: &PolicyContext<'_>) -> bool {
    let Some(document) = document.and_then(Value::as_object) else {
        return false;
    };
    let title_ok = document
        .get("title")
        .and_then(Value::as_str)
        .is_some_and(|title| !title.is_empty() && title.chars().count() <= 100);
    let owner_ok = context.uid.is_some_and(|uid| {
        document.get("createdBy").and_then(Value::as_str) == Some(uid)
    });
    let status_ok = document.get("status").and_then(Value::as_str) == Some("pending")
        || (context.is_admin()
            && document.get("status").and_then(Value::as_str) == Some("published"));
    title_ok && owner_ok && status_ok && (context.is_admin() || context.feature_on("poster"))
}

fn valid_bonus_create(document: Option<&Value>, context: &PolicyContext<'_>) -> bool {
    let Some(document) = document.and_then(Value::as_object) else {
        return false;
    };
    let title_ok = document
        .get("title")
        .and_then(Value::as_str)
        .is_some_and(|title| !title.is_empty() && title.chars().count() <= 60);
    let owner_ok = context.uid.is_some_and(|uid| {
        document.get("createdBy").and_then(Value::as_str) == Some(uid)
    });
    title_ok
        && owner_ok
        && document.get("status").and_then(Value::as_str) == Some("published")
        && (context.is_admin() || context.feature_on("poster"))
}

fn valid_stock_report_create(document: Option<&Value>, context: &PolicyContext<'_>) -> bool {
    let Some(document) = document.and_then(Value::as_object) else {
        return false;
    };
    let note_ok = match document.get("note") {
        None => true,
        Some(Value::String(note)) => note.chars().count() <= 200,
        Some(_) => false,
    };
    note_ok
        && document.get("status").and_then(Value::as_str) == Some("approved")
        && context.uid.is_some_and(|uid| {
            document.get("reporterUid").and_then(Value::as_str) == Some(uid)
        })
        && (context.is_admin() || context.feature_on("poster"))
}

#[cfg(test)]
mod tests {
    use super::{Operation, PolicyContext, authorize};
    use serde_json::json;
    use std::collections::HashMap;

    fn context<'a>(
        uid: Option<&'a str>,
        admin: bool,
        banned: bool,
        features: &'a HashMap<String, bool>,
    ) -> PolicyContext<'a> {
        PolicyContext {
            uid,
            admin,
            banned,
            features,
        }
    }

    #[test]
    fn admin_status_is_derived_from_verified_uid_and_server_allowlist() {
        use crate::auth::FirebaseClaims;

        let features = HashMap::new();
        let claims = FirebaseClaims {
            aud: "project".to_string(),
            auth_time: 1,
            exp: 2,
            iat: 1,
            iss: "https://securetoken.google.com/project".to_string(),
            sub: "admin-user".to_string(),
            user_id: Some("admin-user".to_string()),
            email: None,
            email_verified: Some(true),
        };
        let allowlist = vec!["admin-user".to_string()];
        let ctx = PolicyContext::from_verified_claims(
            Some(&claims),
            &allowlist,
            false,
            &features,
        );

        assert!(ctx.is_admin());
    }

    #[test]
    fn missing_feature_flags_default_to_enabled() {
        let features = HashMap::new();
        let ctx = context(Some("u1"), false, false, &features);
        assert!(authorize(
            "playlists", "u1", Operation::Update,
            Some(&json!({})), Some(&json!({})), &ctx
        ));
    }

    #[test]
    fn disabled_sync_blocks_playlist_write_but_not_delete() {
        let features = HashMap::from([("sync".to_string(), false)]);
        let ctx = context(Some("u1"), false, false, &features);
        assert!(!authorize("playlists", "u1", Operation::Update, None, Some(&json!({})), &ctx));
        assert!(authorize("playlists", "u1", Operation::Delete, Some(&json!({})), None, &ctx));
    }

    #[test]
    fn shared_documents_are_publicly_gettable_but_not_listable() {
        let features = HashMap::new();
        let guest = context(None, false, false, &features);
        assert!(authorize("shared", "s1", Operation::Get, None, None, &guest));
        assert!(!authorize("shared", "s1", Operation::List, None, None, &guest));
    }

    #[test]
    fn banned_users_cannot_create_shared_documents() {
        let features = HashMap::new();
        let banned = context(Some("u1"), false, true, &features);
        assert!(!authorize(
            "shared", "s1", Operation::Create, None,
            Some(&json!({"owner":"u1"})), &banned
        ));
    }

    #[test]
    fn explore_view_increment_is_public_but_cannot_change_other_fields() {
        let features = HashMap::new();
        let guest = context(None, false, false, &features);
        let old = json!({"views": 4, "name": "playlist"});
        let increment = json!({"views": 5, "name": "playlist"});
        let tampered = json!({"views": 5, "name": "changed"});
        assert!(authorize("explore_playlists", "e1", Operation::Update, Some(&old), Some(&increment), &guest));
        assert!(!authorize("explore_playlists", "e1", Operation::Update, Some(&old), Some(&tampered), &guest));
    }

    #[test]
    fn explore_validates_optional_field_types_and_limits() {
        let features = HashMap::new();
        let owner = context(Some("u1"), false, false, &features);
        assert!(authorize(
            "explore_playlists", "e1", Operation::Create, None,
            Some(&json!({"ownerUid":"u1","name":"ok","songs":[]})), &owner
        ));
        assert!(!authorize(
            "explore_playlists", "e1", Operation::Create, None,
            Some(&json!({"ownerUid":"u1","songs":"not-a-list"})), &owner
        ));
    }

    #[test]
    fn reports_require_allowed_keys_and_matching_reporter() {
        let features = HashMap::new();
        let owner = context(Some("u1"), false, false, &features);
        assert!(authorize(
            "reports", "r1", Operation::Create, None,
            Some(&json!({"reporter":"u1","reason":"spam","name":"x"})), &owner
        ));
        assert!(!authorize(
            "reports", "r1", Operation::Create, None,
            Some(&json!({"reporter":"u2","reason":"spam","extra":true})), &owner
        ));
    }

    #[test]
    fn movie_creator_cannot_change_created_by_or_status() {
        let features = HashMap::new();
        let owner = context(Some("u1"), false, false, &features);
        let old = json!({"createdBy":"u1","status":"pending"});
        let changed = json!({"createdBy":"u2","status":"published"});
        assert!(!authorize("movies", "m1", Operation::Update, Some(&old), Some(&changed), &owner));
    }

    #[test]
    fn favorites_create_requires_verified_owner_uid_but_not_unbanned_status() {
        let features = HashMap::new();
        let user = context(Some("u1"), false, true, &features);
        assert!(authorize(
            "favorites", "f1", Operation::Create, None,
            Some(&json!({"uid":"u1","movieId":"m1"})), &user
        ));
        assert!(!authorize(
            "favorites", "f1", Operation::Create, None,
            Some(&json!({"uid":"u2","movieId":"m1"})), &user
        ));
    }

    #[test]
    fn favorites_delete_requires_existing_document_owner() {
        let features = HashMap::new();
        let owner = context(Some("u1"), false, false, &features);
        let other = context(Some("u2"), false, false, &features);
        let existing = json!({"uid":"u1","movieId":"m1"});
        assert!(authorize("favorites", "f1", Operation::Delete, Some(&existing), None, &owner));
        assert!(!authorize("favorites", "f1", Operation::Delete, Some(&existing), None, &other));
    }

    #[test]
    fn favorites_update_checks_existing_owner_only() {
        let features = HashMap::new();
        let owner = context(Some("u1"), false, false, &features);
        let old = json!({"uid":"u1"});
        let changed = json!({"uid":"u2"});
        assert!(authorize("favorites", "f1", Operation::Update, Some(&old), Some(&changed), &owner));
    }

    #[test]
    fn users_are_private_and_only_admin_can_update() {
        let features = HashMap::new();
        let user = context(Some("u1"), false, false, &features);
        assert!(authorize("users", "u1", Operation::Get, None, None, &user));
        assert!(!authorize("users", "u2", Operation::Get, None, None, &user));
        assert!(!authorize("users", "u1", Operation::Update, None, Some(&json!({})), &user));
    }
}
