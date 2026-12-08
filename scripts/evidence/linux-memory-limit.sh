#!/bin/sh
# Evidence on a real Linux kernel, inside a container with a memory limit (never on a machine that
# does other work): FORJEN sees the limit as the machine's memory, a command that outgrows it is
# killed by the kernel and recorded for what the evidence shows, and nothing else is admitted until
# the cooldown after that kill has passed.
#
#   docker run --rm --memory=256m --memory-swap=256m \
#     -v "$PWD/target/debug/forjen:/usr/local/bin/forjen:ro" \
#     -v "$PWD/scripts/evidence:/evidence:ro" ubuntu:24.04 sh /evidence/linux-memory-limit.sh
set -eu

# The queue of this user, where FORJEN finds it by itself: nothing here points at it.
queue="$HOME/.local/state/forjen"
mkdir -p "$queue" /tmp/work
cd /tmp/work
cat > "$queue/config.toml" <<'TOML'
[engine]
memory_floor_mb = 16
interactive_floor_mb = 16
min_disk_free_mb = 0
oom_cooldown_secs = 20

[engine.profiles.small]
memory_mb = 32
TOML

say() { printf '\n== %s\n' "$1"; }
fail() { printf 'FAILED: %s\n' "$1" >&2; exit 1; }

say "the machine FORJEN sees"
forjen engine status
forjen engine snapshot > snapshot.json
grep -q '"limited_by": *"cgroup: .*256 MiB' snapshot.json || fail "the memory limit of the container was not taken as the machine's memory"

say "a small run is admitted"
forjen run --profile small --label small -- true

say "a run larger than the machine is refused at once"
code=0
forjen run --profile heavy --label too-big -- true || code=$?
[ "$code" = 125 ] || fail "a profile that can never fit was not refused (exit $code)"

say "a command that outgrows the limit"
code=0
forjen run --light --label hog --report hog.json -- tail /dev/zero || code=$?
cat hog.json
[ "$code" = 137 ] || fail "the command killed by the kernel did not report 137 (exit $code)"
grep -q '"state": *"interrupted"' hog.json || fail "the run was not recorded as interrupted"
grep -Eq '"class": *"(oom-confirmed|killed-unknown)"' hog.json || fail "a kill by the kernel was given another class"
hog=$(sed -n 's/.*"id": *"\([0-9a-f]\{8\}\).*/\1/p' hog.json | head -1)
forjen runs explain "$hog" | tee explain.txt
grep -q 'kill(s) for memory' explain.txt || grep -q 'for memory' explain.txt || fail "the explanation does not carry the kernel's count"

say "nothing is admitted right after the kernel killed for memory"
code=0
forjen run --profile small --label after-kill --queue-timeout 4 --report after.json -- true || code=$?
cat after.json
[ "$code" = 75 ] || fail "a run was admitted during the cooldown (exit $code)"
grep -q 'critical memory pressure: the kernel killed a process for memory' after.json || fail "the wait does not name the kill"

say "and it is admitted again once the cooldown has passed"
sleep 21
forjen run --profile small --label after-cooldown -- true

say "the record"
forjen runs list
echo "linux-memory-limit: OK"
