# Firebase Staging API smoke test

This optional GitHub Actions check uses a dedicated Firebase Authentication account in the isolated `anime-vinyl-staging` project. It never uses a service-account key and never prints the password or Firebase ID token.

## What it verifies

1. Signs in through Firebase Authentication's Email/Password REST endpoint.
2. Calls the Rust API's `GET /api/v1/me`, which verifies the Firebase ID token and reads the caller's `users/{uid}` document plus `config/features`.
3. Calls `GET /api/v1/poster/movies?limit=1` to verify a real Firestore public read through the caller's token.
4. Calls `GET /api/v1/reports?limit=1` and expects HTTP 403 for the non-admin test account.

The test is read-only against Firestore. It does not create, update, or delete documents.

## Required GitHub Actions secrets

Add these repository secrets under **Settings → Secrets and variables → Actions**:

- `FIREBASE_WEB_API_KEY`: Web API key from the Staging project's Web app Firebase config. This is a client API key, not a service-account private key.
- `FIREBASE_TEST_EMAIL`: Email address of a dedicated Staging-only test user.
- `FIREBASE_TEST_PASSWORD`: Password for that dedicated test user.

The existing `FIREBASE_PROJECT_ID` must remain `anime-vinyl-staging`, and `ADMIN_UIDS` must remain configured.

## Create the test account safely

In Firebase Console, open the **anime-vinyl-staging** project → **Authentication** → **Users** → **Add user**. Create a separate Email/Password account used only for automated tests. Do not use the production account, do not make this user an administrator, and do not paste its password or ID token into chat, source files, workflow YAML, or logs.

Then add the three values above as GitHub Actions repository secrets. Do not create a service account or upload a private key.

## When secrets are absent

The build, unit tests, Docker build, and health smoke test still run. The real Firebase integration step reports **SKIP** until all three optional secrets are configured. A skipped integration step is not evidence that Firebase integration passed.
