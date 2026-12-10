# Firebase Staging API smoke test

This optional GitHub Actions check reuses the existing administrator account in the isolated `anime-vinyl-staging` project. It does not require creating another Firebase user. It never uses a service-account key and never prints the password or Firebase ID token.

## What it verifies

1. Signs in through Firebase Authentication's Email/Password REST endpoint using the existing Staging admin account.
2. Calls the Rust API's `GET /api/v1/me`, verifies the Firebase ID token, confirms the UID is in the server-side `ADMIN_UIDS` allowlist, and reads the caller's `users/{uid}` document plus `config/features`.
3. Calls `GET /api/v1/poster/movies?limit=1` to verify a real Firestore public read through the caller's token.
4. Calls `GET /api/v1/reports?limit=1` and expects HTTP 200 for the configured admin account.

The test is read-only against Firestore. It does not create, update, or delete documents.

## Required GitHub Actions secrets

The repository already has `FIREBASE_PROJECT_ID=anime-vinyl-staging` and `ADMIN_UIDS` configured. Add these three additional repository secrets under **Settings → Secrets and variables → Actions**, if they are not already present:

- `FIREBASE_WEB_API_KEY`: Web API key from the Staging project's Web app Firebase config. This is a client API key, not a service-account private key.
- `FIREBASE_TEST_EMAIL`: Email address of the existing Staging admin account.
- `FIREBASE_TEST_PASSWORD`: Password of that same account's Email/Password provider.

Use the existing account whose UID is already configured in `ADMIN_UIDS`. Do not create another account for this check. Never paste the password or ID token into chat, source files, workflow YAML, or logs.

## When secrets are absent

The build, unit tests, Docker build, and health smoke test still run. The real Firebase integration step reports **SKIP** until all three optional secrets are configured. A skipped integration step is not evidence that Firebase integration passed.
