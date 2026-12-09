# Frontend Rust API migration notes

## Current safety state

The Rust API client is loaded by `index.html` as `api-client.js`, but it is intentionally **not activated**:

- No API base URL is configured.
- No existing Firestore calls in `app.js` or `poster.js` have been replaced.
- Existing Firebase Auth and Firestore flows remain the active production-compatible path.
- The API client does not persist Firebase ID tokens. It requests a fresh token from the currently signed-in Firebase user for each request.
- Do not set `window.AV_API_BASE` until the Rust backend has been deployed and verified in a non-production environment.

After a backend test deployment is available, configure the base URL before `api-client.js` loads, for example with a separate environment-specific config file. Do not put secrets in that file; the API base URL is public.

## Browser API

The adapter exposes `window.AVApi`:

- `AVApi.health()`, `AVApi.me()`
- `AVApi.playlists.getMine()`, `AVApi.playlists.patchMine(fields)`
- `AVApi.shared.get(id)`, `put(id, data)`, `remove(id)`
- `AVApi.explore.list(limit)`, `get(id)`, `publish(id, data)`, `remove(id)`, `incrementView(id)`
- `AVApi.reports.create(data)`, `list(limit)`
- `AVApi.poster.list(collection, {limit, startAfter})`, `listMine(collection, {limit, startAfter})`, `listFavorites({limit, startAfter})`
- Poster create/update/delete methods for favorites, movies, bonuses, stock reports, cinemas, and branches.

Authenticated methods obtain the Firebase ID token from `window.firebaseAuth.auth.currentUser` and send it as a Bearer token. Public reads and the public explore view increment do not require a signed-in user.

## Migration constraints

1. Keep Firebase Authentication in the browser. Rust verifies the Firebase ID token.
2. Keep Firestore Security Rules as the final authorization layer. Rust forwards the caller's token to Firestore.
3. Migrate one feature at a time and compare its data shape and behavior against the current Firestore implementation.
4. Preserve the existing Firestore snapshot-based experience until an equivalent refresh/streaming strategy is implemented. The current HTTP adapter does not emulate `onSnapshot`.
5. Preserve existing field names and data formats. In particular, the frontend currently uses both ISO timestamps and legacy millisecond timestamp strings in different data paths.
6. Do not change the Firebase Console rules or switch the live site to the Rust API as part of adapter setup.
7. Before any production cutover, test create/read/update/delete, ownership, banned-user behavior, admin behavior, feature flags, account deletion, cascade deletes, and concurrent writes against a staging Firebase project.

## Current staged integration

The poster module now has an opt-in read path for movies, bonuses, cinemas, branches, stock reports, favorites, and the signed-in user's own submissions. It activates only when `AVApi.isConfigured()` is true. Until an API base URL is configured, the original Firebase SDK reads remain in use. Poster writes and deletes still use the original Firestore path, so this is not yet a full poster migration.

The next safe step is to deploy the Rust backend to a non-production environment and verify health, identity, and poster read parity against a staging Firebase project. Only then should poster writes be migrated. Playlist sync and real-time updates, admin operations, and account deletion should wait until their existing edge cases have end-to-end coverage.
