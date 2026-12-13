#!/bin/sh
# What GitHub says of a repository's pull requests, releases and deployments, as `delivery-observation`
# lines for `forjen lab observe`:
#
#     adapters/github-deliveries.sh OWNER/NAME [OWNER/NAME...] | forjen lab observe
#
# It asks through `gh`, with the session a person gave it, in one read-only query per repository: FORJEN
# holds no credential and asks nobody. Run it when you want an answer, or on the schedule of your own
# machine. A repository that does not answer is named on stderr and the exit code is 1; what the others
# said is still printed. Needs `gh` and `jq`.
set -eu

[ $# -gt 0 ] || { echo "usage: $0 OWNER/NAME [OWNER/NAME...]" >&2; exit 2; }

# shellcheck disable=SC2016 # GraphQL variables, not the shell's
query='query($owner:String!,$name:String!){repository(owner:$owner,name:$name){
  pullRequests(first:50,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number state headRefOid baseRefName updatedAt url mergeCommit{oid}}}
  releases(first:10,orderBy:{field:CREATED_AT,direction:DESC}){nodes{tagName isDraft publishedAt url tagCommit{oid}}}
  deployments(last:30,orderBy:{field:CREATED_AT,direction:ASC}){nodes{databaseId commitOid environment createdAt latestStatus{state createdAt logUrl}}}}}'

failed=0
for repository in "$@"; do
    case "$repository" in
        */*/* | -* | *[!A-Za-z0-9_./-]*) echo "$repository: not OWNER/NAME" >&2; failed=1; continue ;;
        */*) ;;
        *) echo "$repository: not OWNER/NAME" >&2; failed=1; continue ;;
    esac
    if ! said=$(gh api graphql -f query="$query" -f owner="${repository%%/*}" -f name="${repository#*/}" </dev/null); then
        echo "$repository: GitHub did not answer" >&2
        failed=1
        continue
    fi
    printf '%s' "$said" | jq -c --arg repository "$repository" '
        def seconds: fromdateiso8601;
        def common($kind; $id): {schema: 1, source: "github", source_id: $id, kind: $kind, repository: $repository, observed: (now | floor)};
        def https: select(. != null and startswith("https://"));
        .data.repository
        | (.pullRequests.nodes[] | common("pull"; "pull/\(.number)") + {
              state: (.state | ascii_downcase), name: "\(.number)", commit: .headRefOid, merge_commit: (.mergeCommit.oid // ""),
              target: .baseRefName, url: .url, at: (.updatedAt | seconds)}),
          (.releases.nodes[] | select((.isDraft | not) and .tagCommit != null and .publishedAt != null) | common("release"; "release/\(.tagName)") + {
              state: "observed", name: .tagName, commit: .tagCommit.oid, url: .url, at: (.publishedAt | seconds)}),
          (.deployments.nodes[] | select(.commitOid != null) | common("deployment"; "deployment/\(.databaseId)") + {
              state: ({SUCCESS: "succeeded", FAILURE: "failed", ERROR: "failed", INACTIVE: "superseded", IN_PROGRESS: "running"}[.latestStatus.state // ""] // "pending"),
              name: "\(.databaseId)", commit: .commitOid, environment: .environment,
              url: ([.latestStatus.logUrl | https] | first // ""), at: ((if .latestStatus.state == "INACTIVE" then .createdAt else .latestStatus.createdAt // .createdAt end) | seconds)})'
done
exit "$failed"
