# Anime Vinyl API

This is the isolated Rust backend for the Anime Vinyl web project.

## Current status

- Axum/Tokio HTTP server scaffold
- `GET /api/v1/health` health endpoint
- CORS restricted to the GitHub Pages origin
- Request tracing
- GitHub Actions compile, format, and test checks

## Important safety boundary

This first scaffold does **not** connect to Firebase and does **not** read or write user data. The existing GitHub Pages application continues to use its current Firebase integration. No frontend traffic should be routed here yet.

Firebase Authentication token verification and least-privilege data access must be implemented and tested before any business API is added. Never commit Firebase service-account JSON, private keys, access tokens, or production secrets.

## Local development

Install the stable Rust toolchain, then run:

```sh
cd backend
cargo fmt --check
cargo check
cargo test
cargo run
```

The health endpoint is available at `http://localhost:8080/api/v1/health`.

## Deployment

The backend is intended for a separate Cloud Run service. It is not part of the GitHub Pages deployment. Configure `PORT` through the hosting platform. Do not deploy or connect production traffic until authentication, authorization, validation, and integration tests are complete.
