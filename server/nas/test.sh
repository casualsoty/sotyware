#!/usr/bin/env bash
# Builds the NAS image and runs it with compose.yaml's own restrictions
# (ADR-080), under names and a port of its own: it answers over TLS, writes
# only to /data, keeps its fingerprint over a restart, takes a backup and
# stops cleanly. Needs Docker; removes what it created.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
name="sotyware-nas-test-$$"
port=18788
compose() { docker compose -p "$name" -f "$work/compose.yaml" "$@"; }
cleanup() {
  compose down -v --timeout 5 > /dev/null 2>&1 || true
  rm -rf -- "$work"
}
trap cleanup EXIT
fail() { echo "nas test: $*" >&2; compose logs >&2 || true; exit 1; }

bash "$here/build.sh" "$work" > "$work/build.log" 2>&1 || { cat "$work/build.log" >&2; exit 1; }
sed -i -e "s/container_name: .*/container_name: $name/" -e "s/\"8788:8788\"/\"127.0.0.1:$port:8788\"/" "$work/compose.yaml"
server() { docker exec "$name" /sotyware-server "$@"; }
wait_healthy() {
  for _ in $(seq 40); do
    server health > /dev/null 2>&1 && return 0
    sleep 0.5
  done
  fail "the server does not answer"
}

compose up -d
wait_healthy
curl -fsSk --max-time 5 "https://127.0.0.1:$port/healthz" | grep -q '"status":"ok"' || fail "not reachable from outside the container"
if curl -fsS --max-time 5 "https://127.0.0.1:$port/healthz" > /dev/null 2>&1; then fail "its certificate must not be trusted by itself"; fi
[ "$(docker inspect "$name" --format '{{.Config.User}} {{.HostConfig.ReadonlyRootfs}}')" = "65532 true" ] || fail "it does not run restricted"
before="$(server fingerprint)"
compose logs | grep -qF "$before" || fail "the log does not show the fingerprint"
compose stop
[ "$(docker inspect "$name" --format '{{.State.ExitCode}}')" = 0 ] || fail "it did not stop cleanly"

# A copy taken elsewhere goes in through standard input, as when moving.
docker cp "$name:/data/backups" "$work/backups" > /dev/null
copy="$(ls "$work"/backups/server-*.sqlite3 | head -n 1)"
compose run --rm -T server restore - < "$copy" || fail "restore from standard input"
compose up -d
wait_healthy
[ "$(server fingerprint)" = "$before" ] || fail "the fingerprint changed"
echo "nas test: ok ($before)"
