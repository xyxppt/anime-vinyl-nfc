# Anime Vinyl API

Isolated Rust backend for the Anime Vinyl web project.

## Current status

- Axum/Tokio HTTP server
- `GET /api/v1/health`: process health and Firebase Auth configuration status
- `GET /api/v1/me`: verifies a Firebase Authentication ID token and returns its UID and server-side admin flag
- Firebase public signing certificates are fetched from Google's Secure Token certificate endpoint and cached according to Cache-Control
- `policy.rs` mirrors the supplied Firestore Security Rules as a pure authorization policy with unit tests; its context can only derive admin status from already-verified Firebase claims and the server-side `ADMIN_UIDS` allowlist; it is not yet connected to production database routes
- CORS restricted to the Anime Vinyl GitHub Pages origin
- GitHub Actions formatting, compile, and test checks

## Authentication

Send the Firebase Authentication ID token in this header:

```http
Authorization: Bearer <Firebase-ID-Token>
```

Set `FIREBASE_PROJECT_ID` to the Firebase project ID and `ADMIN_UIDS` to a comma-separated server-side UID allowlist. The verifier checks the RS256 signature, key ID, audience, issuer, expiry, and subject. It does not trust a UID supplied in the request body. Authorization contexts must be constructed from verified claims; admin status is calculated against the server-side allowlist, not supplied as a client-controlled boolean.

## Safety boundary

This backend does **not** access Firestore or Realtime Database and does **not** read or write user data yet. The existing GitHub Pages app remains unchanged. No production frontend traffic should be routed here yet.

Firebase ID token verification is not a substitute for per-resource authorization. Before database routes are added, implement and test user ownership, banned-user checks, feature flags, field validation, and admin authorization in the backend. Firebase Admin privileges bypass Firestore Security Rules; any future privileged data access must reproduce the required rules explicitly.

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
