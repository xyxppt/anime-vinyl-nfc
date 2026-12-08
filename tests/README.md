# Firestore Rules Emulator Tests

This directory contains automated authorization tests for the Anime Vinyl Firestore rules.

## Safety

- These tests run only against the local Firestore Emulator with the reserved `demo-anime-vinyl-rules` project ID.
- The workflow does not contain Firebase production credentials and does not deploy rules.
- Test fixtures are created and cleared inside the emulator only.
- The repository's `firestore.rules` file is a test fixture reconstructed from the rules and permission conditions previously supplied for this project. The original Firebase Console rules were not available as a source file in either Git branch when this harness was added. Therefore, this file must be compared against the current Firebase Console rules before anyone considers deploying it.
- Do not run `firebase deploy --only firestore:rules` as part of this test workflow.

## What is covered

The tests exercise playlist ownership and sync flags; public share reads and ownership; explore playlist validation and public view increments; report creation and admin-only reads; movie and bonus creation/update/delete constraints; cinema and branch admin writes; stock report ownership; and favorites/users access.

## Run locally

Install Node.js 20 or newer, then run from the repository root:

```sh
npm install
npx firebase emulators:exec --project demo-anime-vinyl-rules --only firestore "npm test"
```

The emulator uses port 8080 on localhost. It does not connect to the production Firebase project.
