#!/bin/bash
# Self-test of sotyware-uptime (ADR-070) with curl, openssl and sleep as
# stubs: nothing leaves the machine. CI (ci.yml, account service job) and
# locally:
#   bash server/ops/sotyware-uptime.test.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
stub=$(mktemp -d)
trap 'rm -rf "$stub"' EXIT

# healthz answers what $stub/health holds, line by line per call (the last
# line repeats); "down" fails like an unreachable host. A ping is logged.
cat > "$stub/curl" <<'S'
#!/bin/bash
url=${*: -1}
case $url in
  */healthz)
    n=$(cat "$STUB/calls" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$STUB/calls"
    line=$(sed -n "${n}p" "$STUB/health"); [ -n "$line" ] || line=$(tail -n 1 "$STUB/health")
    [ "$line" = down ] && { echo "curl: (7) Failed to connect" >&2; exit 7; }
    echo "$line" ;;
  *) echo "$url ${*: -2:1}" >> "$STUB/pings" ;;
esac
S
# The certificate expires soon when $stub/cert-expiring exists.
cat > "$stub/openssl" <<'S'
#!/bin/bash
case $1 in
  s_client) cat >/dev/null; echo "-----BEGIN CERTIFICATE-----" ;;
  x509) cat >/dev/null; [ -f "$STUB/cert-expiring" ] && exit 1; exit 0 ;;
esac
S
printf '#!/bin/bash\n:\n' > "$stub/sleep"
chmod 755 "$stub"/*
export PATH="$stub:$PATH" STUB="$stub"

OK='{"api":"v1","database":"ok","items":true,"status":"ok"}'
fail=0
run() { # name, expected exit, health lines, [ping url]
  rm -f "$stub/calls" "$stub/pings" "$stub/cert-expiring"
  printf '%s\n' "$3" > "$stub/health"
  [ "$1" = "an expiring certificate" ] && touch "$stub/cert-expiring"
  out=$(SOTYWARE_UPTIME_PING_URL="${4:-}" bash "$here/sotyware-uptime" https://accounts.example.org/ 2>&1)
  code=$?
  if [ "$code" != "$2" ]; then
    echo "FAIL $1: exit $code, expected $2"; echo "$out"; fail=1
  else
    echo "ok   $1"
  fi
}
pings() { cat "$stub/pings" 2>/dev/null; }
expect() { # name, command that must succeed
  local name=$1; shift
  if "$@"; then echo "ok   $name"; else echo "FAIL $name"; echo "$out"; fail=1; fi
}
# Conditions for expect, which calls them through "$@".
# shellcheck disable=SC2329
has() { case $1 in *"$2"*) return 0 ;; *) return 1 ;; esac; } # text, part
# shellcheck disable=SC2329
lacks() { ! has "$1" "$2"; } # text, part
# shellcheck disable=SC2329
starts() { case $1 in "$2"*) return 0 ;; *) return 1 ;; esac; } # text, start

run "healthy" 0 "$OK" https://hc-ping.example/abc
expect "healthy pings success" [ "$(pings)" = "https://hc-ping.example/abc healthy" ]
expect "the ping URL is never printed" lacks "$out" hc-ping

run "down once, then healthy" 0 "down
$OK" https://hc-ping.example/abc
expect "one ping, success" [ "$(pings)" = "https://hc-ping.example/abc healthy" ]

run "down" 1 "down" https://hc-ping.example/abc
expect "down tried three times" [ "$(cat "$stub/calls")" = 3 ]
expect "down pings /fail with the reason" starts "$(pings)" "https://hc-ping.example/abc/fail healthz did not answer"
expect "down is an error annotation" has "$out" "::error::sotyware-uptime: https://accounts.example.org is not healthy"

run "the database not ok" 1 '{"api":"v1","database":"error","items":true,"status":"ok"}'
expect "the database is named" has "$out" "database is not ok"

run "another answer" 1 '<html>502 Bad Gateway</html>'
run "an expiring certificate" 1 "$OK"
expect "the certificate is named" has "$out" "expires within 14 days"

run "no ping URL, no ping" 0 "$OK"
expect "nothing pinged" [ -z "$(pings)" ]

out=$(bash "$here/sotyware-uptime" http://accounts.example.org 2>&1); code=$?
expect "plain HTTP refused" [ "$code" = 2 ]

exit $fail
