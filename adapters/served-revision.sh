#!/bin/sh
# Which commit an environment serves, asked of the environment itself, as one `delivery-observation` line
# for `forjen lab observe`:
#
#     adapters/served-revision.sh OWNER/NAME ENVIRONMENT URL FIELD [CLONE] | forjen lab observe
#
# URL answers JSON without credentials, and FIELD is the key that holds the commit (`revision`,
# `build.commit`). An environment that says only the start of the commit needs CLONE, a local clone
# where git finds the one commit that starts so; with none, or more than one, nothing is said. What a
# deployment reported is not used: this is what a visitor gets. Needs `curl` and `jq`.
set -eu

[ $# -ge 4 ] || { echo "usage: $0 OWNER/NAME ENVIRONMENT URL FIELD [CLONE]" >&2; exit 2; }
repository=$1 environment=$2 url=$3 field=$4 clone=${5:-}
case "$url" in
    https://*@* | https://*\?*) echo "$environment: an address with credentials or a query is refused" >&2; exit 2 ;;
    https://*) ;;
    *) echo "$environment: not an https address" >&2; exit 2 ;;
esac

said=$(curl -fsS --proto '=https' --max-time 10 --max-filesize 1048576 -H 'Cache-Control: no-cache' -- "$url") || {
    echo "$environment: $url did not answer" >&2
    exit 1
}
commit=$(printf '%s' "$said" | jq -r --arg field "$field" 'getpath($field | split(".")) // "" | strings' 2>/dev/null) || commit=
case "$commit" in
    "" | *[!0-9a-f]*) echo "$environment: $url names no commit in $field" >&2; exit 1 ;;
esac
if [ ${#commit} -ne 40 ] && [ ${#commit} -ne 64 ]; then
    short=$commit
    commit=$([ ${#short} -ge 7 ] && [ -n "$clone" ] && git -C "$clone" rev-parse --verify --quiet "$short^{commit}") || {
        echo "$environment: $short is the start of a commit, and no clone says of which" >&2
        exit 1
    }
fi
jq -cn --arg repository "$repository" --arg environment "$environment" --arg url "$url" --arg commit "$commit" \
    '{schema: 1, source: "served", source_id: $environment, kind: "served", repository: $repository, state: "observed",
      name: $environment, commit: $commit, environment: $environment, url: $url, at: (now | floor), observed: (now | floor)}'
