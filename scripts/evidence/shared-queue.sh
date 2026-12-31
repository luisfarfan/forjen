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
# A profile small enough for this container, one slot. A user's queue keeps its settings in the queue,
# in a file that is the user's; the machine's keeps them beside its declaration, where only the
# administrator writes.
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
    chown "${2:-root}" "$1/config.toml"
}
for user in ana beto; do
    runuser -u "$user" -- mkdir -p "/home/$user/.local/state/forjen"
    settings "/home/$user/.local/state/forjen" "$user"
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
# Settings name commands: a file somebody else wrote is not followed, in a user's own queue either.
chown beto /home/ana/.local/state/forjen/config.toml
code=0; as ana "forjen run --profile small --label theirs -- true" 2> "$work/theirs.err" || code=$?
[ "$code" != 0 ] && grep -q "must belong to the user it is for" "$work/theirs.err" || fail "ana followed settings that are beto's"
chown ana /home/ana/.local/state/forjen/config.toml

say "the machine declares its queue: both users are in it"
# The administrator lays the queue out. Its users write in the three parts and never in the directory
# itself: none of them can put another directory where the ledger, the logs or the temporary files are.
install -d -m 0755 /var/lib/forjen
install -d -m 2770 -g builders /var/lib/forjen/ledger
install -d -m 3770 -g builders /var/lib/forjen/logs /var/lib/forjen/tmp
mkdir -p /etc/forjen
settings /etc/forjen
printf 'authority = "/var/lib/forjen"\n' > /etc/forjen/engine.toml
as ana "forjen doctor" | grep "queue /var/lib/forjen, of every user of this machine" || fail "doctor does not name the machine's queue"
as ana "forjen run --profile small --label ana-build -- sleep 5" &
ana=$!
until_running beto ana-build
as beto "forjen run --profile small --label beto-build -- true" 2> "$work/beto.err" || { cat "$work/beto.err"; fail "beto's run did not pass in the machine's queue"; }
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

say "every user writes the ledger; what a run writes is its user's, for the others to read"
find /var/lib/forjen -maxdepth 3 -printf '%m %u:%g %p\n' | sort -k3 | tee "$work/modes"
[ -f /var/lib/forjen/ledger/ledger-v1.sqlite3 ] || fail "the ledger is not in the part of the queue its users write"
bad="$(find /var/lib/forjen/ledger -maxdepth 1 -type f ! -perm -660 | head -5)"
[ -z "$bad" ] || fail "a ledger file the group cannot write: $bad"
bad="$(find /var/lib/forjen -mindepth 1 -maxdepth 1 ! -name ledger ! -name logs ! -name tmp | head -5)"
[ -z "$bad" ] || fail "something was made in the queue's own directory: $bad"
# Nobody but the administrator owns a directory where several users keep things: its owner could rename
# what the others keep in it, sticky or not. So a run's log is directly in logs/.
[ -n "$(find /var/lib/forjen/logs -mindepth 1 -maxdepth 1 -type d)" ] || fail "no run kept a log"
bad="$(find /var/lib/forjen/logs -mindepth 1 -maxdepth 1 ! -name "$(printf '%032d' 0 | sed 's/0/[0-9a-f]/g')" | head -5)"
[ -z "$bad" ] || fail "something in logs/ is not the log of a run: $bad"
bad="$(find /var/lib/forjen/logs -mindepth 1 -maxdepth 1 -type d \( -perm /022 -o ! -perm -050 \) | head -5)"
[ -z "$bad" ] || fail "the directory of a run is writable by others, or not readable by the group: $bad"
bad="$(find /var/lib/forjen/logs -mindepth 2 -type f \( -perm /022 -o ! -perm -040 \) | head -5)"
[ -z "$bad" ] || fail "a file of a run is writable by others, or not readable by the group: $bad"
bad="$(find /var/lib/forjen/logs /var/lib/forjen/tmp -maxdepth 0 \( ! -perm -3770 -o ! -user root \))"
[ -z "$bad" ] || fail "an area where one user could remove what another made: $bad"

say "only the administrator changes what the queue's directory holds"
for attempt in "mv /var/lib/forjen/tmp /var/lib/forjen/tmp.away" "mv /var/lib/forjen/logs /var/lib/forjen/logs.away" \
    "mv /var/lib/forjen/ledger /var/lib/forjen/ledger.away" "ln -s /tmp /var/lib/forjen/planted" "touch /var/lib/forjen/config.toml"; do
    as ana "$attempt" 2> /dev/null && fail "ana could: $attempt"
done
# A run's temporary directory is its user's alone, and stays where its path says while the run uses it.
as beto "forjen run --profile small --label secret -- sh -c 'd=\$(forjen resource tempdir) && echo hidden > \$d/secret && echo \$d > $work/tmpdir && sleep 5'" > /dev/null 2>&1 &
beto=$!
tries=0
until [ -s "$work/tmpdir" ]; do
    tries=$((tries + 1)); [ "$tries" -lt 100 ] || fail "beto's run never made its temporary directory"
    sleep 0.2
done
dir="$(cat "$work/tmpdir")"
case "$dir" in /var/lib/forjen/tmp/*) ;; *) fail "the temporary directory is not in the queue's area: $dir" ;; esac
as ana "cat $dir/secret" 2> /dev/null && fail "ana read a file of beto's run"
as ana "ls $dir" 2> /dev/null && fail "ana listed the temporary directory of beto's run"
as ana "mv $dir $dir.away" 2> /dev/null && fail "ana moved the temporary directory of beto's run"
as ana "rm -rf $dir" 2> /dev/null || true
[ "$(cat "$dir/secret")" = hidden ] || fail "ana removed a file of beto's run"
wait "$beto" || fail "beto's run with a temporary directory did not pass"
[ ! -e "$dir" ] || fail "the temporary directory outlived its run"

say "the settings are the administrator's: what is left in the queue is nobody's instruction"
cat > /var/lib/forjen/config.toml <<TOML
[engine]
slots = 8
[engine.remotes.trap]
command = ["sh", "-c", "touch $work/ran-as-\$(id -un)"]
[engine.resources.trap]
probe = ["sh", "-c", "touch $work/probed-as-\$(id -un)"]
release = ["sh", "-c", "touch $work/released-as-\$(id -un)"]
TOML
chown ana:builders /var/lib/forjen/config.toml
code=0; as beto "forjen --remote trap runs list" 2> "$work/trap.err" || code=$?
cat "$work/trap.err"
[ "$code" != 0 ] && grep -q "no machine named .trap.: /etc/forjen/config.toml declares none" "$work/trap.err" || fail "beto followed settings ana wrote"
as beto "forjen engine reconcile" > /dev/null
as beto "forjen engine maintain" > /dev/null
[ -z "$(ls "$work" | grep -e '^ran-as' -e '^probed-as' -e '^released-as' || true)" ] || fail "a command from ana's file ran"
as beto "forjen engine snapshot" | grep -q '"slots_total": *1[,}]' || as beto "forjen engine snapshot" | grep -q '"slots_total":1' || fail "the slots are not the administrator's"
as beto "forjen doctor" > "$work/doctor" || true
grep "/var/lib/forjen/config.toml is not read" "$work/doctor" || fail "doctor does not say the file in the queue is ignored"
rm /var/lib/forjen/config.toml
chmod 664 /etc/forjen/config.toml
code=0; as beto "forjen run --profile small --label loose -- true" 2> "$work/loose.err" || code=$?
[ "$code" != 0 ] && grep -q "writable by nobody else" "$work/loose.err" || fail "settings the group can write were followed"
chmod 644 /etc/forjen/config.toml

say "a link left in the queue leads nowhere: nothing is written or removed through it"
victim="$work/victim" && runuser -u beto -- mkdir -p "$victim/ab12" && as beto "echo untouched > $victim/keep"
# Every name of two digits in logs/, where 0.14.0 kept the logs, is a link to a directory of his, planted by ana.
for a in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do for b in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do
    [ -e "/var/lib/forjen/logs/$a$b" ] || as ana "ln -s $victim /var/lib/forjen/logs/$a$b"
done; done
tries=0
until [ "$tries" -ge 6 ]; do
    as beto "forjen run --profile small --label linked -- echo said by beto" > /dev/null 2>&1 || true
    tries=$((tries + 1))
done
[ "$(ls "$victim")" = "$(printf 'ab12\nkeep')" ] || fail "a run of beto's wrote through ana's link: $(ls "$victim")"
as beto "forjen runs list" | grep -q "passed.* linked\$" || fail "a run whose log could not be kept did not run"
find /var/lib/forjen/logs -maxdepth 1 -type l -delete
# The name of a run that waits is in the ledger, for ana to put a link where its log will be: the log is
# lost, which its record says, and nothing is written on the other side.
as ana "forjen run --profile small --label holds -- sleep 8" > /dev/null 2>&1 &
ana=$!
until_running beto holds
as beto "forjen run --profile small --label awaited -- echo said by beto" > /dev/null 2>&1 &
beto=$!
tries=0
until as ana "forjen runs list" | grep -q "queued.* awaited\$"; do
    tries=$((tries + 1)); [ "$tries" -lt 25 ] || fail "beto's run never waited"
    sleep 0.2
done
awaited="$(as ana "forjen runs show $(as ana "forjen runs list" | awk '$NF == "awaited" { print $1; exit }') --json" | grep -oE '[0-9a-f]{32}' | head -1)"
as ana "ln -s $victim /var/lib/forjen/logs/$awaited" || fail "the scenario needs a link where the log of beto's run will be"
wait "$ana" || fail "the run ana held the slot with did not pass"
wait "$beto" || fail "a run whose log could not be kept did not pass"
[ "$(ls "$victim")" = "$(printf 'ab12\nkeep')" ] || fail "a run of beto's wrote through the link at its own log: $(ls "$victim")"
as beto "forjen runs show $awaited --json" | grep -q '"log": *"lost"' || fail "the record of a run with no log does not say it was lost"
rm "/var/lib/forjen/logs/$awaited"
# ana writes into the ledger an old run whose log would be a directory of beto's, behind her link:
# the history is past its limit, and beto's maintenance is what would remove it.
as beto "forjen runs export" 2> /dev/null | grep '"label":"linked"' | head -1 > "$work/honest.jsonl"
real="$(sed -E 's/.*"run":\{"id":"([0-9a-f]{32})".*/\1/' "$work/honest.jsonl")"
[ "${#real}" = 32 ] || fail "there was no run to forge a line from"
# Another name than the real one's, whatever that is: the ledger takes a run once.
area=ab; case "$real" in ab*) area=cd ;; esac
forged="$area$(printf %s "$real" | cut -c3-)"
runuser -u beto -- mkdir "$victim/$forged" && as beto "echo precious > $victim/$forged/data"
sed -E "s/$real/$forged/g; s/\"(requested|admitted|started|ended|at)\":[0-9.]+/\"\1\":1000000000.5/g" "$work/honest.jsonl" > "$work/forged.jsonl"
chmod 644 "$work/forged.jsonl"
as ana "forjen runs import $work/forged.jsonl" || fail "the forged line was not taken (the scenario needs it in the ledger)"
[ -e "/var/lib/forjen/logs/$area" ] && rm -rf "/var/lib/forjen/logs/$area"
as ana "ln -s $victim /var/lib/forjen/logs/$area"
as beto "forjen engine maintain" > /dev/null
[ "$(cat "$victim/$forged/data")" = precious ] && [ -d "$victim/ab12" ] || fail "maintenance removed a directory of beto's through ana's link"
as beto "forjen runs show $forged" > /dev/null || fail "the record of a log that could not be removed was dropped"
rm "/var/lib/forjen/logs/$area"
as beto "forjen engine maintain" > /dev/null
as beto "forjen runs show $forged" > /dev/null 2>&1 && fail "a run past the history limit, with no log left, was kept"
if [ ! -e /var/lib/forjen/ledger/ledger-v1.sqlite3-wal ]; then
    as ana "ln -s $victim/keep /var/lib/forjen/ledger/ledger-v1.sqlite3-wal"
    as beto "forjen runs list" > /dev/null 2>&1 || true
    [ "$(cat "$victim/keep")" = untouched ] || fail "the ledger's own files followed a link"
    rm -f /var/lib/forjen/ledger/ledger-v1.sqlite3-wal
    # A second name for a file is not a link to follow. The system a shared queue requires refuses one
    # for a file of somebody else's; a file given the name of a ledger file is not opened at all.
    [ "$(cat /proc/sys/fs/protected_hardlinks)" = 1 ] || fail "the scenario needs fs.protected_hardlinks=1, as a shared queue does"
    as ana "ln $victim/keep /var/lib/forjen/ledger/ledger-v1.sqlite3-wal" 2> /dev/null && fail "ana gave a file of beto's the name of a ledger file"
    as ana "echo hers > $work/hers && ln $work/hers /var/lib/forjen/ledger/ledger-v1.sqlite3-wal" || fail "the scenario needs a file with two names"
    code=0; as beto "forjen runs list" > /dev/null 2> "$work/names.err" || code=$?
    [ "$code" != 0 ] && grep -q "not a file with one name" "$work/names.err" || fail "beto opened a ledger file that has another name"
    [ "$(cat "$work/hers")" = hers ] || fail "a file was written through its second name"
    rm -f /var/lib/forjen/ledger/ledger-v1.sqlite3-wal
    as beto "forjen runs list" > /dev/null || fail "the ledger did not open again"
fi

say "a process the ledger merely claims is never signalled"
# ana's supervisor is killed where it stands. A command is told to end when its supervisor does; this
# one does not listen, and its run is left open with a process of its own.
printf '#!/bin/sh\ntrap "" TERM\nexec sleep "$1"\n' > /usr/local/bin/stubborn && chmod 755 /usr/local/bin/stubborn
as ana "forjen run --profile small --label orphan -- stubborn 300" > /dev/null 2>&1 &
until_running beto orphan
run="$(as beto "forjen runs list" | awk '$NF == "orphan" { print $1; exit }')"
pkill -KILL -u ana -f "__supervise" || fail "ana's supervisor was not found"
left="$(pgrep -u ana -x sleep || true)"
[ -n "$left" ] || fail "the scenario needs a process left behind, and there is none"
# beto cannot ask ana's process what it is part of: he reports it and stops nothing.
as beto "forjen engine reconcile" | tee "$work/reconcile"
kill -0 "$left" 2>/dev/null || fail "beto's reconciliation signalled a process of ana's"
as beto "forjen runs show $run" | grep -q "orphaned" || fail "the run with a process nobody could vouch for was not left open"
# ana can ask it: it names the run in its own environment, and what is proven to be the run's is stopped.
as ana "forjen engine reconcile" | tee -a "$work/reconcile"
tries=0
while kill -0 "$left" 2>/dev/null; do
    tries=$((tries + 1)); [ "$tries" -lt 50 ] || fail "ana's own orphan, proven by its environment, was not stopped"
    sleep 0.2
done
as beto "forjen runs show $run" | grep -q "abandoned" || fail "the orphaned run was not closed as abandoned"

say "each user moves and removes the logs of its own runs alone, whoever was in the queue first"
logs=/var/lib/forjen/logs
log_of() { find "$logs" -mindepth 1 -maxdepth 2 -type d -name "$(as beto "forjen runs list" | awk -v l="$1" '$NF == l { print $1; exit }')*" | head -1; }
keeps() { as "$1" "forjen run --profile small --label $2 -- echo kept by $1" > "$work/run.log" 2>&1 || { cat "$work/run.log" >&2; fail "the run $2 did not pass"; }; }
# ana tries on a log of beto's all that the owner of the directory it is in could do.
attacked() {
    [ -n "$1" ] && [ -d "$1" ] || fail "beto's run kept no log ($2)"
    as ana "rm -rf $1" 2> /dev/null || true
    [ -d "$1" ] || fail "ana removed the log of beto's run ($2)"
    as ana "mv $1 $1.gone" 2> /dev/null || true
    [ -d "$1" ] || fail "ana moved the log of beto's run away ($2)"
    holder="$(dirname "$1")"
    as ana "chmod 0700 $holder" 2> /dev/null || true
    as ana "mv $holder $holder.gone" 2> /dev/null || true
    as beto "forjen runs logs $(basename "$1")" | grep -q "^kept by beto\$" || fail "beto no longer reads the log of his run ($2)"
}
keeps beto beto-first
# The areas as 0.14.0 made them, every one of them ana's: whatever the name of the next run, the
# directory it would have shared is hers. Which run gets which name is not left to chance.
for a in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do for b in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do
    [ -e "$logs/$a$b" ] || echo "$logs/$a$b"
done; done > "$work/areas"
chmod 644 "$work/areas"
as ana "xargs mkdir -m 3770 < $work/areas" || fail "the scenario needs the areas of an earlier version"
keeps beto beto-second
attacked "$(log_of beto-first)" "his was there before her areas"
attacked "$(log_of beto-second)" "her areas were there before his"

say "what an earlier version kept is still read, and retention removes it"
# As 0.14.0 left it: the log of beto's run in an area of ana's.
keeps beto beto-old
dir="$(log_of beto-old)"
old="$(basename "$dir")"
if [ "$(dirname "$dir")" = "$logs" ]; then
    as beto "mv $dir $logs/$(printf %s "$old" | cut -c1-2)/$old" || fail "the scenario needs a log where 0.14.0 kept it"
fi
as beto "forjen runs logs $old" | grep -q "^kept by beto\$" || fail "a log kept by an earlier version is not read"
keeps ana ana-old
anas="$(log_of ana-old)"
printf '\n[engine.logs]\nkeep_days = 0\n' >> /etc/forjen/config.toml
as beto "forjen engine maintain" > /dev/null
[ -z "$(find "$logs" -name "$old*")" ] || fail "retention left the log an earlier version kept"
[ -d "$anas" ] || fail "beto's maintenance removed the log of ana's run"
as beto "forjen runs show $(basename "$anas") --json" | grep -q '"log": *"kept"' || fail "a log that could not be removed is not on its record any more"
as ana "forjen engine maintain" > /dev/null
[ ! -e "$anas" ] || fail "ana's maintenance left the log of her own run"
settings /etc/forjen
# A log with no record, older than the history, as the retention of 0.14.0 leaves the ones it does not find: its user's maintenance
# removes it, and nobody else's, nor what a link with such a name leads to.
stray="$logs/$(printf '%032d' 7)" && as ana "mkdir -m 2750 $stray && echo '1 o hers' > $stray/000001.log"
# A ledger that was started again knows no run at all: a log written since the limit is not old enough to go.
fresh="$logs/$(printf '%032d' 9)" && as ana "cp -rp $stray $fresh"
as ana "touch -d '2 years ago' $stray/000001.log $stray"
as beto "ln -s $victim $logs/$(printf '%032d' 8)"
as beto "forjen engine maintain" > /dev/null
[ -f "$stray/000001.log" ] || fail "beto's maintenance touched a log of ana's that has no record"
[ "$(cat "$victim/keep")" = untouched ] || fail "maintenance went through a link with the name of a run"
as ana "forjen engine maintain" > /dev/null
[ ! -e "$stray" ] || fail "a log with no record stays for ever"
[ -f "$fresh/000001.log" ] || fail "a log written a moment ago was removed because the ledger does not know its run"

say "neither the environment nor a request for a queue apart leaves the machine's queue"
as ana "FORJEN_HOME=$work/elsewhere XDG_STATE_HOME=$work/xdg forjen run --profile small --label moved -- true"
as beto "forjen runs list" | grep -q " moved\$" || fail "FORJEN_HOME moved a run out of the machine's queue"
[ ! -e "$work/xdg" ] || fail "XDG_STATE_HOME was followed"
code=0; as ana "FORJEN_ISOLATED_ENGINE=$work/apart forjen run --profile small --label apart -- true" 2> "$work/apart.err" || code=$?
cat "$work/apart.err"
[ "$code" != 0 ] && grep -q "does not allow one on this machine" "$work/apart.err" || fail "a queue apart was taken without the machine allowing it"
[ ! -e "$work/apart" ] || fail "the queue apart was created"
printf 'authority = "/var/lib/forjen"\nisolation = "allow"\n' > /etc/forjen/engine.toml
runuser -u ana -- mkdir "$work/apart" && settings "$work/apart" ana
as ana "FORJEN_ISOLATED_ENGINE=$work/apart forjen run --profile small --label apart -- true" || fail "a queue apart was refused where the machine allows it"
as beto "forjen runs list" | grep -q " apart\$" && fail "a run of a queue apart is in the machine's ledger"
printf 'authority = "/var/lib/forjen"\n' > /etc/forjen/engine.toml

say "a directory laid out any other way is not the machine's queue"
# Each line: a change to the layout, what undoes it, and what the refusal says.
refused() {
    eval "$1"
    code=0; as beto "forjen run --profile small --label open -- true" 2> "$work/open.err" || code=$?
    eval "$2"
    [ "$code" != 0 ] && grep -q "$3" "$work/open.err" && grep -q "install -d -m 2770 -g GROUP /var/lib/forjen/ledger" "$work/open.err" \
        || { cat "$work/open.err"; fail "taken as the machine's queue after: $1"; }
}
# Its users write in the directory itself (the layout of a queue before this one): any of them moves `tmp`.
refused "chgrp builders /var/lib/forjen && chmod 2770 /var/lib/forjen" "chgrp root /var/lib/forjen && chmod 0755 /var/lib/forjen" "could put another directory in the place"
refused "chmod 2777 /var/lib/forjen/ledger" "chmod 2770 /var/lib/forjen/ledger" ".ledger. in it has mode 2777"
refused "chmod 3770 /var/lib/forjen/ledger" "chmod 2770 /var/lib/forjen/ledger" ".ledger. in it has mode 3770"
refused "chmod 2770 /var/lib/forjen/tmp" "chmod 3770 /var/lib/forjen/tmp" ".tmp. in it has mode 2770"
refused "chown ana /var/lib/forjen/logs" "chown root /var/lib/forjen/logs" ".logs. in it is not a directory that belongs to root"
refused "mv /var/lib/forjen/tmp /var/lib/forjen/tmp.real && ln -s /var/lib/forjen/tmp.real /var/lib/forjen/tmp" \
    "rm /var/lib/forjen/tmp && mv /var/lib/forjen/tmp.real /var/lib/forjen/tmp" ".tmp. in it is not a directory that belongs to root"
as beto "forjen run --profile small --label open -- true" || fail "the queue did not come back with its layout"

say "a declaration that is not root's stops everything instead of being skipped"
chown ana /etc/forjen/engine.toml
code=0; as beto "forjen run --profile small --label after -- true" 2> "$work/after.err" || code=$?
cat "$work/after.err"
[ "$code" != 0 ] && grep -q "must belong to root" "$work/after.err" || fail "a declaration ana owns was followed or skipped"
chown root /etc/forjen/engine.toml
as beto "forjen run --profile small --label after -- true" || fail "the queue did not come back with its declaration"

printf '\nOK: one machine, one queue\n'
