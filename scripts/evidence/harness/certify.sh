#!/bin/sh
# Certification of the organizational harness, reproduced from a clean checkout:
#
#   sh scripts/evidence/harness/certify.sh
#
# 1. runs the scenarios (crates/forjen-cli/tests/harness_certify.rs) on synthetic organizations;
# 2. builds a synthetic workspace of REPOS repositories (default 200: four stacks, ten teams, a legacy
#    harness in every fifth) in a temporary directory and times `harness discover`, `harness import` and
#    `harness plan` over it;
# 3. measures the bytes each agent loads at the start of a session, from the harness root and from a
#    repository the harness manages.
#
# Everything is written to $OUT/evidence.md (default target/harness-evidence). Nothing leaves the temporary
# directory, nothing is fetched, no secret is read, and no script of any repository runs.
#
# Variables: REPOS (200), OUT, FORJEN (a binary to use instead of building one), SKIP_SCENARIOS=1.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
checkout="$(cd "$here/../../.." && pwd)"
REPOS="${REPOS:-200}"
OUT="${OUT:-$checkout/target/harness-evidence}"
case "$OUT" in /*) ;; *) OUT="$PWD/$OUT" ;; esac

say() { printf '\n== %s\n' "$1"; }
fail() { printf 'FAILED: %s\n' "$1" >&2; exit 1; }
now_ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'; }

if [ -z "${FORJEN:-}" ]; then
    say "build"
    (cd "$checkout" && cargo build --locked -p forjen-cli)
    FORJEN="$checkout/target/debug/forjen"
fi
[ -x "$FORJEN" ] || fail "$FORJEN is not executable"
if [ "${SKIP_SCENARIOS:-0}" != 1 ]; then
    say "scenarios"
    (cd "$checkout" && cargo test -p forjen-cli --locked --test harness_certify)
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM
export FORJEN_HOME="$work/home" FORJEN_CACHE_DIR="$work/home/cache" FORJEN_ISOLATED_ENGINE="$work/home"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
unset FORJEN_ORG
mkdir -p "$FORJEN_HOME" "$work/ws" "$OUT"
git_() { git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c init.defaultBranch=main "$@"; }

say "synthetic workspace of $REPOS repositories"
review='---
name: review
description: Review a diff.
---
Read the diff first.
'
i=1
while [ "$i" -le "$REPOS" ]; do
    dir="$work/ws/team-$((i % 10))/svc-$i"
    mkdir -p "$dir"
    printf 'svc-%s\n' "$i" > "$dir/README.md"
    case $((i % 4)) in
        0) printf '[package]\nname = "svc-%s"\nversion = "0.1.0"\n' "$i" > "$dir/Cargo.toml" ;;
        1) printf '[project]\nname = "svc-%s"\nversion = "0.1.0"\n' "$i" > "$dir/pyproject.toml" ;;
        2) printf '{"name":"svc-%s"}\n' "$i" > "$dir/package.json"; printf '{}\n' > "$dir/tsconfig.json" ;;
        3) printf 'module example.invalid/svc-%s\n\ngo 1.22\n' "$i" > "$dir/go.mod" ;;
    esac
    if [ $((i % 5)) -eq 0 ]; then
        mkdir -p "$dir/.claude/skills/review"
        printf '%s' "$review" > "$dir/.claude/skills/review/SKILL.md"
    fi
    git_ -C "$dir" init -q
    git_ -C "$dir" add -A
    git_ -C "$dir" commit -q -m "first of svc-$i"
    i=$((i + 1))
done

say "discover, import, plan"
t0="$(now_ms)"
"$FORJEN" harness discover "$work/ws" --json > "$work/discover.json" || [ $? -eq 1 ] || fail "discover could not judge the workspace"
discover_ms=$(($(now_ms) - t0))
found="$(grep -c '"identity": "git:' "$work/discover.json" || true)"
[ "$found" -eq "$REPOS" ] || fail "discover found $found repositories of $REPOS"

(cd "$work" && "$FORJEN" harness init harness --org acme --with github,gitlab,claude,codex --yes > /dev/null)
t0="$(now_ms)"
(cd "$work/harness" && "$FORJEN" harness import ../ws --yes > "$work/import.txt") || [ $? -eq 1 ] || fail "import failed"
import_ms=$(($(now_ms) - t0))
listed="$(grep -c '^\[\[repo\]\]' "$work/harness/fleet.toml" || true)"
[ "$listed" -eq "$REPOS" ] || fail "fleet.toml lists $listed repositories of $REPOS"

# Every repository of the fleet adopts the harness (`adopt = "local"`: its files stay out of version
# control); one `update` installs the organization's pack and runs `forjen init` in each. Plan judges only a
# repository where FORJEN is installed, so this is what makes its timing meaningful.
(cd "$work/harness" && perl -0pi -e 's|^(path = "[^"]*"\n)|$1adopt = "local"\n|gm' fleet.toml)
t0="$(now_ms)"
(cd "$work/harness" && "$FORJEN" harness update --yes > "$work/update.txt") || fail "update failed: $(tail -5 "$work/update.txt")"
update_ms=$(($(now_ms) - t0))

t0="$(now_ms)"
(cd "$work/harness" && "$FORJEN" harness plan > "$work/plan.txt") || [ $? -eq 1 ] || fail "plan could not judge the fleet: $(head -5 "$work/plan.txt")"
plan_ms=$(($(now_ms) - t0))
current="$(grep -c '^current ' "$work/plan.txt" || true)"
[ "$current" -eq "$REPOS" ] || fail "plan finds $current repositories current of $REPOS"

managed="$(cd "$work/harness" && sed -n 's|^path = "\(.*\)"$|\1|p' fleet.toml | head -1)"
managed="$(cd "$work/harness/$managed" && pwd)"
[ -f "$managed/AGENTS.md" ] || fail "update did not adopt $managed"

say "bytes loaded per session"
# What an agent reads before the person types anything: the instruction file it starts with (Claude Code
# reads CLAUDE.md and what it imports with @AGENTS.md; Codex reads AGENTS.md) and the front matter (name and
# description) of each skill it lists. The body of a skill is read only when the skill is used.
front() { awk 'NR == 1 && $0 != "---" { exit } { print } NR > 1 && $0 == "---" { exit }' "$1" | wc -c; }
bytes() { if [ -f "$1" ]; then wc -c < "$1" | tr -d ' '; else echo 0; fi; }
skills() { total=0; for f in "$1"/*/SKILL.md; do [ -f "$f" ] && total=$((total + $(front "$f"))); done; echo "$total"; }
agent_bytes() { # DIR AGENT
    dir="$1"
    if [ "$2" = claude ]; then
        total=$(bytes "$dir/CLAUDE.md")
        if [ -f "$dir/CLAUDE.md" ] && grep -q '@AGENTS.md' "$dir/CLAUDE.md"; then total=$((total + $(bytes "$dir/AGENTS.md"))); fi
        echo $((total + $(skills "$dir/.claude/skills")))
    else
        echo $(($(bytes "$dir/AGENTS.md") + $(skills "$dir/.agents/skills")))
    fi
}
root_claude="$(agent_bytes "$work/harness" claude)"
root_codex="$(agent_bytes "$work/harness" codex)"
repo_claude="$(agent_bytes "$managed" claude)"
repo_codex="$(agent_bytes "$managed" codex)"

{
    printf '# Harness certification evidence\n\n'
    printf -- '- forjen: %s\n- machine: %s %s\n- synthetic repositories: %s (ten teams, Rust, Python, TypeScript and Go; a legacy harness in every fifth)\n\n' \
        "$("$FORJEN" --version | sed 's/^forjen //')" "$(uname -s)" "$(uname -m)" "$REPOS"
    printf '## Timings (milliseconds, one run, this machine)\n\n| step | ms |\n|---|---|\n'
    printf '| harness discover (%s repositories) | %s |\n| harness import | %s |\n| harness plan (%s repositories) | %s |\n| harness update (%s adoptions) | %s |\n\n' \
        "$REPOS" "$discover_ms" "$import_ms" "$REPOS" "$plan_ms" "$REPOS" "$update_ms"
    printf '## Bytes an agent loads at the start of a session\n\n| from | claude | codex |\n|---|---|---|\n'
    printf '| harness root | %s | %s |\n| managed repository | %s | %s |\n' "$root_claude" "$root_codex" "$repo_claude" "$repo_codex"
} > "$OUT/evidence.md"

cat "$OUT/evidence.md"
printf '\nWritten to %s\n' "$OUT/evidence.md"
