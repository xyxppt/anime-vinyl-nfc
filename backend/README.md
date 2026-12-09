# Anime Vinyl API

Isolated Rust backend for the Anime Vinyl web project.

## Current status

- Axum/Tokio HTTP server
- `GET /api/v1/health`: process health and Firebase Auth configuration status
- `GET /api/v1/me`: verifies a Firebase Authentication ID token, then reads the caller's `users/{uid}` profile and public `config/features` document through Firestore REST using that same user token; returns UID, admin/banned status, and parsed feature flags
- Firestore REST transport now has authenticated document-level get/create/replace/delete methods; these are internal building blocks and are not yet exposed as public API routes
- Firebase public signing certificates are fetched from Google's Secure Token certificate endpoint and cached according to Cache-Control
- `policy.rs` mirrors the supplied Firestore Security Rules as a pure authorization policy with unit tests; its context derives admin status from verified Firebase claims and the server-side `ADMIN_UIDS` allowlist, and receives banned/feature state loaded from Firestore
- CORS restricted to the Anime Vinyl GitHub Pages origin
- GitHub Actions formatting, compile, and test checks

## Authentication

Send the Firebase Authentication ID token in this header:

```http
Authorization: Bearer <Firebase-ID-Token>
```

Set `FIREBASE_PROJECT_ID` to the Firebase project ID and `ADMIN_UIDS` to a comma-separated server-side UID allowlist. The verifier checks the RS256 signature, key ID, audience, issuer, expiry, and subject. It does not trust a UID supplied in the request body. Authorization contexts must be constructed from verified claims; admin status is calculated against the server-side allowlist, not supplied as a client-controlled boolean.

## Safety boundary

The only currently exposed API route that accesses Firestore is the read-only `GET /api/v1/me` lookup for `users/{uid}` and `config/features`. The internal REST transport now contains write methods, but no public route calls them yet; no Firestore writes are performed by the running API. The backend does not access Realtime Database. Requests use the caller's Firebase ID token, so the existing Firestore Security Rules remain active. The existing GitHub Pages app remains unchanged. No production frontend traffic should be routed here yet.

Firebase ID token verification is not a substitute for per-resource authorization. Before data mutation routes are added, implement and test user ownership, banned-user checks, feature flags, field validation, and admin authorization in the backend. Firebase Admin privileges bypass Firestore Security Rules; any future privileged data access must reproduce the required rules explicitly.

Never commit Firebase service-account JSON, private keys, access tokens, or production secrets. Use managed identity / Secret Manager for later Cloud Run deployment.

## Local development

Install the stable Rust toolchain:

```sh
cd backend
cargo fmt --check
cargo check
cargo test
cargo run
```

The health endpoint is available at `http://localhost:8080/api/v1/health`.

## Deployment

The backend is intended for a separate Cloud Run service, not GitHub Pages. Configure `PORT`, `FIREBASE_PROJECT_ID`, and `ADMIN_UIDS` in the hosting environment. Do not deploy or connect production traffic until authentication, authorization, validation, and integration tests are complete.
