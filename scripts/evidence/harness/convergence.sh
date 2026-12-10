#!/bin/sh
# The everyday life of an organization's harness with `forjen harness update` and no script of its own: two
# synthetic organizations on one machine, each with N repositories adopted locally. For each scenario: wall
# time, exit, files written and files removed under the workspaces and FORJEN_HOME, lock files touched, and the
# git and forjen processes started. On macOS each command runs under `sandbox-exec` with the network denied and
# every write outside OUT_DIR denied, so isolation is enforced, not only observed.
#
#   sh scripts/evidence/harness/convergence.sh FORJEN_BIN [OUT_DIR] [N_REPOS]
#
# OUT_DIR must not exist or be empty (default: a new temporary directory): nothing is ever deleted outside it.
# Names, paths and contents are synthetic.
set -u
BIN="$1"; OUT="${2:-}"; N="${3:-20}"
if [ -z "$OUT" ]; then
  OUT=$(mktemp -d "${TMPDIR:-/tmp}/harness-convergence.XXXXXX")
elif [ -e "$OUT" ] && { [ ! -d "$OUT" ] || [ -n "$(ls -A "$OUT")" ]; }; then
  echo "$OUT exists and is not an empty directory: name a new one, nothing is deleted" >&2; exit 2
fi
mkdir -p "$OUT/shims" "$OUT/tmp"; OUT="$(cd "$OUT" && pwd -P)"
echo "results in $OUT"
SB="$OUT/confined.sb"; printf '(version 1)
(allow default)
(deny network*)
(deny file-write*)
(allow file-write* (subpath "%s") (subpath "/dev"))
' "$OUT" > "$SB"
command -v sandbox-exec > /dev/null || { echo "sandbox-exec not found: network and writes are not confined in this run" >&2; sandbox() { "$@"; }; }
command -v sandbox-exec > /dev/null && sandbox() { sandbox-exec -f "$SB" "$@"; }
export FORJEN_HOME="$OUT/home" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null TMPDIR="$OUT/tmp"
unset FORJEN_ORG
REALGIT=$(command -v git)
printf '#!/bin/sh\necho git >> %s/calls.log\nexec %s "$@"\n' "$OUT" "$REALGIT" > "$OUT/shims/git"
printf '#!/bin/sh\necho forjen >> %s/calls.log\nexec %s "$@"\n' "$OUT" "$BIN" > "$OUT/shims/forjen"
chmod +x "$OUT/shims/git" "$OUT/shims/forjen"
G() { "$REALGIT" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c init.defaultBranch=main "$@"; }
now() { python3 -c 'import time;print(time.time())'; }
# The files a command may change: the workspaces and FORJEN_HOME, git's own objects and index aside.
files() { find "$OUT/ws" "$OUT/home" -type f ! -path '*/.git/objects/*' ! -path '*/.git/index' ! -name '*.lock' 2>/dev/null | sort; }

# measure LABEL DIR CMD...: wall time, exit, files written and removed, lock files touched, subprocesses.
measure() {
  label="$1"; dir="$2"; shift 2
  : > "$OUT/calls.log"; files > "$OUT/before.txt"; touch "$OUT/marker"; sleep 1
  t0=$(now)
  (cd "$dir" && PATH="$OUT/shims:$PATH" sandbox "$@" > "$OUT/last.out" 2>&1); rc=$?
  t1=$(now)
  files > "$OUT/after.txt"
  writes=$(find "$OUT/ws" "$OUT/home" -newer "$OUT/marker" -type f ! -path '*/.git/objects/*' ! -name '*.lock' ! -path '*/.git/index' 2>/dev/null | wc -l | tr -d ' ')
  removed=$(comm -23 "$OUT/before.txt" "$OUT/after.txt" | wc -l | tr -d ' ')
  locks=$(find "$OUT/ws" "$OUT/home" -newer "$OUT/marker" -type f -name '*.lock' 2>/dev/null | wc -l | tr -d ' ')
  procs=$(wc -l < "$OUT/calls.log" | tr -d ' ')
  printf '%-36s exit=%-3s secs=%-6s files_written=%-5s files_removed=%-4s lock_files_touched=%-3s subprocesses=%s\n' \
    "$label" "$rc" "$(python3 -c "print(round($t1-$t0,2))")" "$writes" "$removed" "$locks" "$procs" | tee -a "$OUT/metrics.txt"
  grep -i 'operation not permitted' "$OUT/last.out" | head -3 | sed 's/^/  CONFINEMENT: /' | tee -a "$OUT/metrics.txt"
}

org() {  # org NAME: a harness root and N repositories, all adopted locally
  name="$1"; ws="$OUT/ws/$name"; mkdir -p "$ws"
  for i in $(seq 1 "$N"); do
    r="$ws/svc$i"; mkdir -p "$r"; echo "svc$i" > "$r/README.md"; printf 'def f():\n    return %s\n' "$i" > "$r/main.py"
    (cd "$r" && G init -q && G add -A && G commit -q -m "first of $name svc$i")
  done
  (cd "$ws" && "$BIN" harness init harness --org "$name" --yes > /dev/null)
  P="$ws/harness/packs/$name"; mkdir -p "$P/skills/review" "$P/rules"
  printf -- '---\nname: review\ndescription: Review a change of %s before merging it.\n---\n\nRead the diff, run the tests.\n' "$name" > "$P/skills/review/SKILL.md"
  printf '# Commits\n\nWrite commit messages in English.\n' > "$P/rules/commits.md"
  printf '# Python\n\nType every public function.\n' > "$P/rules/python.md"
  printf '\n[skills.review]\nstatus = "active"\nconsumers = ["_all"]\n\n[rules.commits]\nstatus = "active"\nconsumers = ["_all"]\n\n[rules.python]\nstatus = "active"\nconsumers = ["python"]\n' >> "$P/pack.toml"
  {
    echo "schema = 1"
    for i in $(seq 1 "$N"); do
      id="git:$(cd "$ws/svc$i" && G rev-list --max-parents=0 HEAD)"
      tags='["backend"]'; [ $((i % 2)) -eq 0 ] && tags='["backend", "python"]'
      printf '\n[[repo]]\npath = "../svc%s"\nid = "%s"\ntags = %s\npacks = ["%s"]\nadopt = "local"\n' "$i" "$id" "$tags" "$name"
    done
  } > "$ws/harness/fleet.toml"
}

org acme
org globex
H1="$OUT/ws/acme/harness"; H2="$OUT/ws/globex/harness"

measure "acme: full fleet, first adoption"   "$H1" forjen harness update --worktrees --yes
measure "acme: no-op rerun"                  "$H1" forjen harness update --worktrees --yes
grep -q 'Nothing to do.' "$OUT/last.out" && echo "  (said: Nothing to do.)" | tee -a "$OUT/metrics.txt"
measure "acme: dry run (no-op)"              "$H1" forjen harness update --worktrees --dry-run
measure "acme: plan"                         "$H1" forjen harness plan
measure "acme: validate"                     "$H1" forjen harness validate

# One skill changes: a new version of the pack.
P="$H1/packs/acme"
printf -- '---\nname: review\ndescription: Review a change of acme before merging it.\n---\n\nRead the diff, run the tests, read the plan.\n' > "$P/skills/review/SKILL.md"
sed -i.bak 's/^version = "0.1.0"/version = "0.1.1"/' "$P/pack.toml" && rm -f "$P/pack.toml.bak"
measure "acme: one skill changed"            "$H1" forjen harness update --worktrees --yes
measure "acme: no-op after the change"       "$H1" forjen harness update --worktrees --yes

# A tag changes in the fleet: only that repository's profile and files move.
python3 - "$H1/fleet.toml" <<'EOF2'
import sys; p=sys.argv[1]; s=open(p).read(); open(p,'w').write(s.replace('tags = ["backend"]','tags = ["backend", "python"]',1))
EOF2
measure "acme: one repository's tags changed" "$H1" forjen harness update --worktrees --yes

# A new worktree, hydrated by `forjen update` (what a session-start or worktree-setup hook runs).
(cd "$OUT/ws/acme/svc3" && G worktree add -q -b task "$OUT/ws/acme/svc3-task")
measure "acme: new worktree, forjen update"  "$OUT/ws/acme/svc3-task" forjen update --yes
measure "acme: new worktree, rerun"          "$OUT/ws/acme/svc3-task" forjen update --yes

# Partial: one repository lags (a file FORJEN wrote is gone).
rm -f "$OUT/ws/acme/svc5/.claude/rules/commits.md"
measure "acme: one repository lags"          "$H1" forjen harness update --worktrees --yes

# Old checkout: the pack source goes back to 0.1.0 contents.
sed -i.bak 's/^version = "0.1.1"/version = "0.1.0"/' "$P/pack.toml" && rm -f "$P/pack.toml.bak"
# (the update is expected to refuse it: exit 1, nothing written or removed)
measure "acme: old checkout of the source"   "$H1" forjen harness update --worktrees --yes
grep -E 'is 0.1.0, the installed' "$OUT/last.out" | head -1 | sed 's/^/  /' | tee -a "$OUT/metrics.txt"
sed -i.bak 's/^version = "0.1.0"/version = "0.1.1"/' "$P/pack.toml" && rm -f "$P/pack.toml.bak"

# Second organization on the same machine, no script of its own.
measure "globex: full fleet, first adoption" "$H2" forjen harness update --worktrees --yes
measure "globex: no-op rerun"                "$H2" forjen harness update --worktrees --yes
measure "acme: no-op after globex"           "$H1" forjen harness update --worktrees --yes

echo "== isolation" | tee -a "$OUT/metrics.txt"
ls "$OUT/home/orgs" | tee -a "$OUT/metrics.txt"
[ ! -e "$OUT/home/packs" ] && echo "no pack in the global namespace" | tee -a "$OUT/metrics.txt"
grep -l 'org = "globex"' "$OUT"/ws/acme/svc*/.git/forjen/forjen.toml 2>/dev/null | wc -l | sed 's/^/acme profiles naming globex: /' | tee -a "$OUT/metrics.txt"
for d in "$OUT"/ws/*/svc*; do [ -z "$(cd "$d" && G status --porcelain)" ] || echo "DIRTY $d"; done | tee -a "$OUT/metrics.txt"
echo "git status clean in every repository unless listed above" | tee -a "$OUT/metrics.txt"
grep -c CONFINEMENT "$OUT/metrics.txt" | sed 's/^/writes or connections refused by the sandbox: /' | tee -a "$OUT/metrics.txt"
