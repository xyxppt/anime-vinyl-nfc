#!/usr/bin/env bash
set -euo pipefail

# Optional real Firebase Staging smoke test.
# Uses the existing staging administrator account configured in ADMIN_UIDS.
# Never print the API key, password, or Firebase ID token.

: "${FIREBASE_PROJECT_ID:=anime-vinyl-staging}"
if [[ -z "${FIREBASE_WEB_API_KEY:-}" || -z "${FIREBASE_TEST_EMAIL:-}" || -z "${FIREBASE_TEST_PASSWORD:-}" ]]; then
  echo "SKIP: add FIREBASE_WEB_API_KEY, FIREBASE_TEST_EMAIL, and FIREBASE_TEST_PASSWORD GitHub Actions secrets to enable real Staging API checks."
  exit 0
fi

if [[ "$FIREBASE_PROJECT_ID" != "anime-vinyl-staging" ]]; then
  echo "ERROR: refusing to run against a non-staging Firebase project."
  exit 1
fi

if [[ -z "${ADMIN_UIDS:-}" ]]; then
  echo "ERROR: ADMIN_UIDS is required."
  exit 1
fi

BASE_URL="${AV_API_BASE_URL:-http://127.0.0.1:8081}"
CONTAINER_NAME="anime-vinyl-api-staging-integration"
AUTH_RESPONSE=""
ID_TOKEN=""
ME_RESPONSE=""
MOVIES_RESPONSE=""
REPORTS_STATUS=""

cleanup() {
  docker stop "$CONTAINER_NAME" >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker run --detach --rm \
  --name "$CONTAINER_NAME" \
  --publish 8081:8080 \
  --env PORT=8080 \
  --env FIREBASE_PROJECT_ID="$FIREBASE_PROJECT_ID" \
  --env ADMIN_UIDS="$ADMIN_UIDS" \
  --env RUST_LOG=warn \
  anime-vinyl-api:test >/dev/null

for attempt in $(seq 1 30); do
  if curl --silent --fail "$BASE_URL/api/v1/health" >/dev/null; then
    break
  fi
  if [[ "$attempt" == "30" ]]; then
    echo "ERROR: Staging integration API container did not become ready."
    exit 1
  fi
  sleep 1
done

AUTH_RESPONSE="$(curl --silent --show-error --fail \
  --header "Content-Type: application/json" \
  --data "$(jq -n --arg email "$FIREBASE_TEST_EMAIL" --arg password "$FIREBASE_TEST_PASSWORD" '{email:$email,password:$password,returnSecureToken:true}')" \
  "https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword?key=$FIREBASE_WEB_API_KEY")"

ID_TOKEN="$(jq -er '.idToken' <<<"$AUTH_RESPONSE")"
unset AUTH_RESPONSE

ME_RESPONSE="$(curl --silent --show-error --fail \
  --header "Authorization: Bearer $ID_TOKEN" \
  "$BASE_URL/api/v1/me")"

jq -e '
  (.uid | type == "string" and length > 0)
  and (.email | type == "string" and length > 0)
  and (.banned == false)
  and (.features | type == "object")
' <<<"$ME_RESPONSE" >/dev/null

TEST_UID="$(jq -r '.uid' <<<"$ME_RESPONSE")"
if ! tr ',' '\n' <<<"$ADMIN_UIDS" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//' | grep -Fxq "$TEST_UID"; then
  echo "ERROR: signed-in staging account UID does not match the configured ADMIN_UIDS."
  exit 1
fi
jq -e '.admin == true' <<<"$ME_RESPONSE" >/dev/null

MOVIES_RESPONSE="$(curl --silent --show-error --fail \
  --header "Authorization: Bearer $ID_TOKEN" \
  "$BASE_URL/api/v1/poster/movies?limit=1")"
jq -e 'type == "array"' <<<"$MOVIES_RESPONSE" >/dev/null

REPORTS_STATUS="$(curl --silent --output /dev/null --write-out '%{http_code}' \
  --header "Authorization: Bearer $ID_TOKEN" \
  "$BASE_URL/api/v1/reports?limit=1")"
if [[ "$REPORTS_STATUS" != "200" ]]; then
  echo "ERROR: expected staging admin reports access to return 200; got $REPORTS_STATUS."
  exit 1
fi

unset ID_TOKEN ME_RESPONSE MOVIES_RESPONSE
echo "PASS: Firebase Auth sign-in, verified admin /me, Firestore-backed public movies read, and admin reports access."
