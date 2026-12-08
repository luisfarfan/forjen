#!/bin/sh
# Evidence on a real Linux kernel, inside a container (never on a machine that does other work): one
# machine, two users, and what stands between them and two queues that cannot count each other.
#
#   docker run --rm -v "$PWD/target/debug/forjen:/usr/local/bin/forjen:ro" \
#     -v "$PWD/scripts/evidence:/evidence:ro" ubuntu:24.04 sh /evidence/shared-queue.sh
set -eu

say() { printf '\n== %s\n' "$1"; }
fail() { printf 'FAILED: %s\n' "$1" >&2; exit 1; }
# Each user runs with the environment of whoever started this script: HOME is root's all along, and
# the queue of each is found all the same.
as() { user="$1"; shift; runuser -u "$user" -- sh -c "cd /tmp && $*"; }
until_running() {
    tries=0
    until as "$1" "forjen runs list" | grep -q "running.* $2\$"; do
        tries=$((tries + 1)); [ "$tries" -lt 100 ] || fail "$2 never ran"
        sleep 0.2
    done
}

groupadd builders
useradd -m -G builders ana
useradd -m -G builders beto
work="$(mktemp -d)" && chmod 777 "$work"
# The settings of a queue live in the queue: a profile small enough for this container, one slot.
settings() {
    cat > "$1/config.toml" <<'TOML'
[engine]
slots = 1
memory_floor_mb = 16
interactive_floor_mb = 16
min_disk_free_mb = 0
shared_memory_limit = 1.0

[engine.profiles.small]
memory_mb = 32
TOML
}
for user in ana beto; do
    runuser -u "$user" -- mkdir -p "/home/$user/.local/state/forjen"
    settings "/home/$user/.local/state/forjen"
done

say "no declaration: each user has a queue, and neither starts work beside the other's"
as ana "forjen run --profile small --label ana-build -- sleep 6" &
ana=$!
until_running ana ana-build
as beto "forjen run --profile small --label beto-build --queue-timeout 60 -- true" 2> "$work/beto.err" || fail "beto's run did not pass once ana's ended"
wait "$ana" || fail "ana's run did not pass"
cat "$work/beto.err"
grep -q "another FORJEN queue has a run going on this machine" "$work/beto.err" || fail "beto's run was not held while ana's ran"
[ "$(as beto "forjen runs list" | grep -c 'ana-build' || true)" = 0 ] || fail "two users without a declaration share no ledger"
[ -f /home/ana/.local/state/forjen/ledger-v1.sqlite3 ] || fail "ana's queue is not in the home the user database gives her"
[ ! -e /root/.local/state/forjen ] || fail "HOME was followed: a queue appeared in root's home"

say "the machine declares its queue: both users are in it"
install -d -m 2770 -g builders /var/lib/forjen
settings /var/lib/forjen
mkdir -p /etc/forjen
printf 'authority = "/var/lib/forjen"\nisolation = "deny"\n' > /etc/forjen/engine.toml
as ana "forjen doctor" | grep "queue /var/lib/forjen, of every user of this machine" || fail "doctor does not name the machine's queue"
as ana "forjen run --profile small --label ana-build -- sleep 5" &
ana=$!
until_running beto ana-build
as beto "forjen run --profile small --label beto-build -- true" 2> "$work/beto.err" || fail "beto's run did not pass in the machine's queue"
wait "$ana" || fail "ana's run did not pass in the machine's queue"
cat "$work/beto.err"
grep -q "beto-build is waiting for room" "$work/beto.err" || fail "beto's run did not wait for the one slot ana's held"
grep -q "another FORJEN queue" "$work/beto.err" && fail "runs of one queue were taken for another's"
as ana "forjen runs list" | tee "$work/list"
[ "$(grep -c -e 'ana-build' -e 'beto-build' "$work/list")" = 2 ] || fail "the two runs are not in one ledger"

say "one user stops the other's run: the order goes through the ledger, not through a signal"
as ana "forjen run --profile small --label long -- sh -c 'echo started by ana; sleep 300'" > /dev/null 2> "$work/long.err" &
ana=$!
until_running beto long
run="$(as beto "forjen runs list" | awk '$NF == "long" { print $1; exit }')"
as beto "forjen runs cancel $run"
code=0; wait "$ana" || code=$?
[ "$code" = 143 ] || fail "ana's run ended with $code, not as cancelled"
as beto "forjen runs logs $run" | grep -q "started by ana" || fail "beto cannot read the log of ana's run"

say "what the queue keeps belongs to the group, level by level"
find /var/lib/forjen -maxdepth 3 -printf '%m %u:%g %p\n' | sort -k3 | tee "$work/modes"
bad="$(find /var/lib/forjen -mindepth 1 \( -type d ! -perm -2770 -o -type f ! -perm -060 \) ! -path '/var/lib/forjen/tmp/*' ! -name config.toml ! -name summary.json | head -5)"
[ -z "$bad" ] || fail "not writable by the group: $bad"

say "neither the environment nor a request for a queue apart leaves the machine's queue"
as ana "FORJEN_HOME=$work/elsewhere XDG_STATE_HOME=$work/xdg forjen run --profile small --label moved -- true"
as beto "forjen runs list" | grep -q " moved\$" || fail "FORJEN_HOME moved a run out of the machine's queue"
[ ! -e "$work/xdg" ] || fail "XDG_STATE_HOME was followed"
code=0; as ana "FORJEN_ISOLATED_ENGINE=$work/apart forjen run --profile small --label apart -- true" 2> "$work/apart.err" || code=$?
cat "$work/apart.err"
[ "$code" != 0 ] && grep -q "does not allow one on this machine" "$work/apart.err" || fail "a queue apart was allowed where the machine forbids it"
[ ! -e "$work/apart" ] || fail "the queue apart was created"

say "a declaration that is not root's stops everything instead of being skipped"
chown ana /etc/forjen/engine.toml
code=0; as beto "forjen run --profile small --label after -- true" 2> "$work/after.err" || code=$?
cat "$work/after.err"
[ "$code" != 0 ] && grep -q "must belong to root" "$work/after.err" || fail "a declaration ana owns was followed or skipped"
chown root /etc/forjen/engine.toml
as beto "forjen run --profile small --label after -- true" || fail "the queue did not come back with its declaration"

printf '\nOK: one machine, one queue\n'
