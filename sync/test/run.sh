#!/bin/sh
# Run test/api.mjs against a fresh local server (its own D1 state in a temp folder), first with
# REQUIRE_SUBSCRIPTION off, then on. Port: $PORT (default 8790); the mock Play API uses 8791.
set -eu
cd "$(dirname "$0")/.."
PORT=${PORT:-8790}
STATE=$(mktemp -d "${TMPDIR:-/tmp}/zsp-sync-test.XXXXXX")
node test/env.mjs > "$STATE/test.env"
npx wrangler d1 migrations apply zsp-sync --local --persist-to "$STATE" > "$STATE/migrate.log" 2>&1
PID=
stop() { [ -n "$PID" ] && kill "$PID" 2>/dev/null; wait 2>/dev/null || true; }
trap stop EXIT INT TERM
for req in 0 1; do
  npx wrangler dev --port "$PORT" --persist-to "$STATE" --env-file "$STATE/test.env" \
    --var "REQUIRE_SUBSCRIPTION:$req" --show-interactive-dev-session=false > "$STATE/dev-$req.log" 2>&1 &
  PID=$!
  node test/api.mjs "http://localhost:$PORT" || { echo "server log: $STATE/dev-$req.log" >&2; exit 1; }
  if [ "${RUST:-}" = 1 ]; then  # the Rust clients' ignored tests, too
    (cd .. && ZSP_SYNC_URL="http://localhost:$PORT" cargo test -q -p zsp-sync -p zsp-ffi -p zsp-android -- --ignored) ||
      { echo "server log: $STATE/dev-$req.log" >&2; exit 1; }
  fi
  stop
  PID=
done
rm -rf "$STATE"
