#!/bin/bash
# Self-test of sotyware-deploy (ADR-061): success, the same binary again,
# rollback of binary and database when /healthz stays silent, a damaged
# binary, other commands, a failed backup, pruning. It replaces files under
# /usr/local and /var/lib, so it runs ONLY as root in a disposable
# container; CI (ci.yml, account service job):
#   docker run --rm -v "$PWD/server/ops:/ops:ro" debian:bookworm-slim bash /ops/sotyware-deploy.test.sh
# systemd, curl, journalctl, runuser and sleep are stubs; the server
# "binaries" are shell scripts.
set -u
[ -f /.dockerenv ] && [ "$(id -u)" = 0 ] || { echo "run this only as root in a disposable container (see the header)" >&2; exit 2; }
mkdir -p /work
cp /ops/sotyware-deploy /work/sotyware-deploy
mkdir -p /usr/local/bin /usr/local/sbin /var/lib/sotyware/backups /stub
cp /work/sotyware-deploy /usr/local/sbin/sotyware-deploy
useradd --system sotyware 2>/dev/null || true
cat > /stub/systemctl <<'S'
#!/bin/bash
echo "systemctl $*" >> /stub/log
case "$1 $2" in
  "start sotyware-server") cp /usr/local/bin/sotyware-server /stub/running ;;
  "stop sotyware-server") rm -f /stub/running ;;
  "start sotyware-backup.service") [ -f /stub/backup-fails ] && exit 1 ;;
esac
exit 0
S
cat > /stub/curl <<'S'
#!/bin/bash
grep -q GOOD /stub/running 2>/dev/null && echo '{"status":"ok"}' && exit 0
exit 22
S
printf '#!/bin/bash\nexit 0\n' > /stub/journalctl
cat > /stub/runuser <<'S'
#!/bin/bash
shift 3; exec "$@"
S
printf '#!/bin/bash\n:\n' > /stub/sleep
chmod 755 /stub/*
export PATH=/stub:$PATH
mk() { # name health version
  cat > "/work/$1" <<B
#!/bin/bash
# $2
case "\$1" in
  version) echo "sotyware-server $3" ;;
  backup) cp "\$SOTYWARE_SERVER_DB" "\$2" ;;
  restore) cp "\$SOTYWARE_SERVER_DB" "\$SOTYWARE_SERVER_DB.aside"; cp "\$2" "\$SOTYWARE_SERVER_DB" ;;
esac
B
  chmod 755 "/work/$1"
}
mk old GOOD 0.1.0; mk new GOOD 0.2.0; mk broken BAD 0.3.0
reset() { cp /work/old /usr/local/bin/sotyware-server; echo olddb > /var/lib/sotyware/server.sqlite3; cp /work/old /stub/running; rm -f /stub/log /stub/backup-fails; }
run() { local f=$1; shift; /usr/local/sbin/sotyware-deploy "$@" < "/work/$f"; }
sum() { sha256sum "/work/$1" | cut -d' ' -f1; }
fail=0; check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fail=1; fi; }

reset; out=$(run new "deploy $(sum new)" 2>&1); rc=$?
check "success installs, keeps the old and a copy" '[ $rc = 0 ] && cmp -s /work/new /usr/local/bin/sotyware-server && cmp -s /work/old /usr/local/bin/sotyware-server.previous && ls /var/lib/sotyware/backups/pre-deploy-*.sqlite3 >/dev/null && grep -q "running sotyware-server 0.2.0" <<<"$out"'
check "backup off the host ran before the stop" 'grep -n . /stub/log | grep -q "1:systemctl start sotyware-backup.service" && sed -n 2p /stub/log | grep -q "stop sotyware-server"'
out=$(run new "deploy $(sum new)" 2>&1); rc=$?
check "same binary again: nothing to do, no restart" '[ $rc = 0 ] && grep -q "already installed" <<<"$out" && ! grep -q "stop" <(sed -n "3,\$p" /stub/log)'

reset; out=$(run broken "deploy $(sum broken)" 2>&1); rc=$?
check "unhealthy: rolls back binary and database" '[ $rc = 1 ] && cmp -s /work/old /usr/local/bin/sotyware-server && grep -q "rolled back to the previous service" <<<"$out" && [ "$(cat /var/lib/sotyware/server.sqlite3)" = olddb ]'

reset; out=$(run new "deploy $(sum old)" 2>&1); rc=$?
check "damaged: refused, nothing touched" '[ $rc = 1 ] && grep -q "arrived damaged" <<<"$out" && cmp -s /work/old /usr/local/bin/sotyware-server && [ ! -f /stub/log ]'

reset; out=$(run new "rm -rf /" 2>&1); rc=$?
check "any other command: refused" '[ $rc = 1 ] && grep -q usage <<<"$out" && [ ! -f /stub/log ]'
reset; out=$(run new "deploy $(sum new); id" 2>&1); rc=$?
check "appended command: refused" '[ $rc = 1 ] && grep -q usage <<<"$out"'

reset; touch /stub/backup-fails; out=$(run new "deploy $(sum new)" 2>&1); rc=$?
check "backup fails: nothing changed, service not stopped" '[ $rc = 1 ] && grep -q "backup before the update failed" <<<"$out" && cmp -s /work/old /usr/local/bin/sotyware-server && ! grep -q stop /stub/log'

reset; for i in 1 2 3 4 5 6 7; do touch "/var/lib/sotyware/backups/pre-deploy-2026010${i}T000000Z.sqlite3"; touch -d "2026-01-0$i" "/var/lib/sotyware/backups/pre-deploy-2026010${i}T000000Z.sqlite3"; done
run new "deploy $(sum new)" >/dev/null 2>&1
check "keeps the newest five copies" '[ $(ls /var/lib/sotyware/backups/pre-deploy-*.sqlite3 | wc -l) = 5 ]'
exit $fail
