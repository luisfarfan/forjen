#!/bin/sh
# Evidence with real services: a run starts a throwaway PostgreSQL server in a container, a run
# inside it creates a database, and FORJEN removes exactly what was registered when each run ends.
# What nobody registered (another database on the same server, another container) is named and left.
# A build of another kind runs at the same time on the same machine, admitted beside them.
#
# Needs a container client (FORJEN_DOCKER, default `docker`) and the forjen binary (FORJEN, default
# `forjen`). Everything it creates carries this process's number in its name and is removed at the end.
#
#   FORJEN=target/debug/forjen PG_IMAGE=postgres:16-alpine sh scripts/evidence/adapters.sh
set -eu

forjen="$(command -v "${FORJEN:-forjen}")"
docker="${FORJEN_DOCKER:-docker}"
image="${PG_IMAGE:-postgres:16-alpine}"
here="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
server="forjen-ev-pg-$$"
stranger="forjen-ev-other-$$"
# A queue apart: this evidence must not hold, or be held by, the real work of the machine it runs on.
export FORJEN_ISOLATED_ENGINE="$work/home" FORJEN_DOCKER="$docker" FORJEN_PG_PREFIX="ev_$$_"
unset FORJEN_RUN_ID || true

cleanup() {
    "$docker" rm --force --volumes "$server" "$stranger" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

say() { printf '\n== %s\n' "$1"; }
fail() { printf 'FAILED: %s\n' "$1" >&2; exit 1; }
databases() { psql -qtA -c "SELECT datname FROM pg_database WHERE datname LIKE 'ev_$$_%' ORDER BY 1"; }

# The adapters reach the server through `psql`. Here it is the one inside the server's own container:
# no port is published and no password exists.
mkdir -p "$work/bin" "$FORJEN_ISOLATED_ENGINE"
cat > "$work/bin/psql" <<WRAP
#!/bin/sh
exec "$docker" exec -i -e PGDATABASE -e PGCONNECT_TIMEOUT "$server" psql -U postgres "\$@"
WRAP
chmod +x "$work/bin/psql"
PATH="$work/bin:$(dirname "$forjen"):$PATH"
export PATH

cat > "$FORJEN_ISOLATED_ENGINE/config.toml" <<TOML
[engine.profiles.service]
memory_mb = 256

[engine.profiles.bundle]
memory_mb = 256

[engine.resources.container]
probe = ["$here/adapters/docker-container.sh", "probe"]
release = ["$here/adapters/docker-container.sh", "release"]
usage = ["$here/adapters/docker-container.sh", "usage"]
list = ["$here/adapters/docker-container.sh", "list"]

[engine.resources.postgres-database]
probe = ["$here/adapters/postgres-database.sh", "probe"]
release = ["$here/adapters/postgres-database.sh", "release"]
usage = ["$here/adapters/postgres-database.sh", "usage"]
list = ["$here/adapters/postgres-database.sh", "list"]
TOML

# What the inner run does: a database of its own, registered, and it "forgets" to drop it.
cat > "$work/suite.sh" <<SUITE
set -eu
psql -q -c 'CREATE DATABASE ev_$$_suite'
token="\$(forjen resource register --kind postgres-database --name ev_$$_suite --disk-mb 64)"
psql -q -c "COMMENT ON DATABASE ev_$$_suite IS 'forjen:\$token'"
psql -q -d ev_$$_suite -c 'CREATE TABLE t AS SELECT generate_series(1, 1000) AS n'
echo "suite: 1 passed"
SUITE

# What the outer run does: the server, registered; the inner run; and a database nobody registers.
cat > "$work/session.sh" <<SESSION
set -eu
token="\$(forjen resource register --kind container --name $server --memory-mb 256)"
"$docker" run -d --name $server --label forjen.token="\$token" -e POSTGRES_HOST_AUTH_METHOD=trust "$image" >/dev/null
tries=0
# The image first starts a server for its own setup, on the socket only, and stops it: the server that
# stays is the one that also answers on the network address.
until "$docker" exec $server pg_isready -q -h 127.0.0.1 -U postgres >/dev/null 2>&1; do
    tries=\$((tries + 1)); [ "\$tries" -lt 60 ] || { echo "the server did not come up" >&2; exit 1; }
    sleep 1
done
psql -q -c 'CREATE DATABASE ev_$$_someone_elses'
forjen run --profile service --label suite --test -- sh "$work/suite.sh"
echo "after the suite: \$(psql -qtA -c "SELECT string_agg(datname, ' ' ORDER BY datname) FROM pg_database WHERE datname LIKE 'ev_$$_%'")" > "$work/after-suite"
forjen engine reconcile > "$work/reconcile" 2>&1 || true
SESSION

say "a container nobody registers, started before anything else"
"$docker" run -d --name "$stranger" --label forjen.token=not-on-any-book "$image" sleep 600 >/dev/null

say "the session (server, suite, what each leaves) while a build runs beside it"
# The session asks first and the build only once the session is on record: the order of the queue is
# the order of asking, so on a machine with room for one it is always the build that waits.
forjen run --profile service --label session --report "$work/session.json" -- sh "$work/session.sh" &
session_client=$!
tries=0
until forjen runs list | grep -q " session\$"; do
    tries=$((tries + 1)); [ "$tries" -lt 60 ] || fail "the session was never recorded"
    sleep 1
done
# The build ends when the suite has run: where the machine has room for both, they are certain to
# have run together. Where it has room for one, the build waits for the session in the queue.
forjen run --profile bundle --label frontend-build --report "$work/build.json" -- \
    sh -c "n=0; until [ -e '$work/after-suite' ] || [ \$n -ge 300 ]; do n=\$((n + 1)); sleep 1; done; echo 'bundle: built'" &
build_client=$!
wait "$session_client" || fail "the session did not pass"
wait "$build_client" || fail "the build that ran beside the session did not pass"

cat "$work/after-suite"
grep -q "after the suite: ev_$$_someone_elses\$" "$work/after-suite" || fail "the suite's database was not dropped when it ended, or another one was"
cat "$work/reconcile"
grep -q "postgres-database \`ev_$$_someone_elses\` ([0-9]* MiB of disk)" "$work/reconcile" || fail "the database nobody registered was not named with what it occupies and where"
grep -q "container \`$stranger\`" "$work/reconcile" || fail "the container nobody registered was not named"

say "after the session"
"$docker" inspect "$server" >/dev/null 2>&1 && fail "the server the session registered is still there"
"$docker" inspect "$stranger" >/dev/null 2>&1 || fail "a container nobody registered was removed"
forjen resource list --all
forjen runs list
session="$(sed -n 's/.*"id": *"\([0-9a-f]\{8\}\).*/\1/p' "$work/session.json" | head -1)"
forjen runs show "$session" | sed -n '1,40p'
grep -q '"cleanup": *"cleaned"' "$work/session.json" || fail "the session is not recorded as cleaned"
build="$(sed -n 's/.*"id": *"\([0-9a-f]\{8\}\).*/\1/p' "$work/build.json" | head -1)"
forjen runs explain "$build" > "$work/build-explained"
cat "$work/build-explained"
# One admission decided for both. Where there is room for two, the record of the build names the session
# it ran beside; on a small machine there is room for one, and the record says what it waited for: the
# cores of a machine of two, the one background slot of a machine of four.
if grep -q "at the same time: .* session " "$work/build-explained"; then
    echo "the build ran beside the session"
elif grep -Eq "waited .* because (CPU reservations are full|heavy slots are reserved)" "$work/build-explained"; then
    echo "the build waited for the session: this machine has room for one"
else
    fail "the build's record shows neither the session it ran beside nor the wait for it"
fi
echo "adapters: OK"
