# Firestore Rules parity audit

Date: 2026-12-09  
Branch: `develop/rust-backend-v2`  
Scope: compare the Emulator fixture in `../firestore.rules` with the previously supplied Firebase Rules permission conditions recorded for this project.

## Important source limitation

The original rules were supplied in the conversation, not as a versioned source file. The exact original message text is not currently available as a retrievable file, so this is a semantic audit against the recorded rule conditions, not a byte-for-byte source comparison. Do not deploy the fixture based on this document. Before any production deployment, export/copy the current rules from Firebase Console and compare the complete text.

## Semantic parity matrix

| Match path | Recorded intended permission conditions | Fixture review |
|---|---|---|
| `config/{docId}` | Public read; admin-only write | Matches |
| `playlists/{userId}` | Owner read/create/update/delete; create/update require admin or sync enabled; no banned-user check | Matches. A banned owner can still write their own playlist; owner can delete when sync is disabled. |
| `shared/{shareId}` | Public get; list admin-only; create requires signed-in, not banned, owner UID match, admin or share enabled; update admin OR eligible owner with immutable owner and share enabled; delete admin OR eligible owner | Matches |
| `explore_playlists/{exploreId}` | Public read; create requires signed-in, not banned, owner UID match, valid fields, admin or explore enabled; update admin OR eligible owner with immutable owner, valid fields and feature enabled OR views-only increment by exactly one; delete admin OR eligible owner | Matches. The views-only branch intentionally does not require sign-in or non-banned status. |
| `reports/{reportId}` | Admin-only read/update/delete; create requires signed-in, not banned, exact allowed keys, reporter UID match and bounded string fields | Matches |
| `movies/{movieId}` | Public read; create requires signed-in, not banned, valid title/creator/status and admin or poster enabled; update admin OR eligible creator with immutable creator/status; delete admin OR creator, without a banned check | Matches |
| `bonuses/{bonusId}` | Public read; create requires signed-in, not banned, valid title/creator/published status and admin or poster enabled; update admin OR eligible creator with immutable creator/status; delete admin OR creator, without a banned check | Matches |
| `cinemas/{cinemaId}`, `branches/{branchId}` | Public read; admin-only writes | Matches |
| `stock_reports/{reportId}` | Public read; create requires signed-in, not banned, approved status, optional bounded note, reporter UID match and admin or poster enabled; update admin-only; delete admin OR signed-in reporter owner, without a banned check | Matches |
| `favorites/{favoriteId}` | Read requires signed-in and existing resource UID match; create requires signed-in and new resource UID match; update/delete require signed-in and existing resource UID match. No banned check and no immutable-UID check on update. | Matches |
| `users/{userId}` | Read requires signed-in and own UID or admin; update admin-only; no create/delete grant | Matches |

## Known edge cases intentionally preserved

- Playlist writes do not add a `!isBanned()` condition.
- Explore public view increments can be made by anonymous or banned callers, but may change only `views`, which must increase by exactly one.
- Movie/bonus creator deletion and stock-report owner deletion do not add a banned-user restriction.
- Favorites update/delete are authorized against the existing document's `uid`; the recorded rule does not require the new UID to remain unchanged on update.
- Missing feature flags default to enabled; only an explicit `enabled: false` disables a feature.
- Admin authorization uses the recorded UID allowlist.

## Test coverage status

The current Emulator run passed 32 tests. Those tests establish that the fixture parses and that the listed test cases behave as expected; they do not prove every row and edge case above has an individual test, nor do they prove byte-for-byte parity with the live Firebase Console rules.

Recommended next test additions:
- config public read and admin-only writes;
- shared owner update/delete, admin override, and feature-disabled behavior;
- explore admin override, feature-disabled owner updates, and exact views increment boundaries;
- report field allowlist, length limits, and banned-user rejection;
- movie/bonus creator update invariants and feature-disabled creation;
- stock-report owner delete and banned-user delete behavior;
- favorites update/delete ownership and the existing-UID update edge case;
- users owner/admin reads and denied create/delete.

## Deployment safety

This audit and the Emulator workflow are development-only. No production Firestore rules were changed or deployed. Keep the current Firebase Console rules as the production source of truth until a complete source comparison has been performed and explicitly approved.
