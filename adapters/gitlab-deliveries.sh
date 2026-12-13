#!/bin/sh
# What GitLab says of a project's merge requests, releases and deployments, as `delivery-observation`
# lines for `forjen lab observe`:
#
#     adapters/gitlab-deliveries.sh GROUP/NAME [GROUP/SUBGROUP/NAME...] | forjen lab observe
#
# It asks through `glab api`, with the session a person gave it and for the instance `glab` is set to
# (GITLAB_HOST): FORJEN holds no credential and asks nobody. A project that does not answer is named on
# stderr and the exit code is 1; what the others said is still printed. Needs `glab` and `jq`.
set -eu

[ $# -gt 0 ] || { echo "usage: $0 GROUP/NAME [GROUP/NAME...]" >&2; exit 2; }

# shellcheck disable=SC2016 # jq variables, not the shell's
common='def seconds: sub("\\.[0-9]+"; "") | if test("Z$") then fromdateiso8601
        else capture("^(?<t>.*)(?<s>[+-])(?<h>[0-9]{2}):?(?<m>[0-9]{2})$") | ((.t + "Z") | fromdateiso8601) - ((if .s == "-" then -1 else 1 end) * ((.h | tonumber) * 3600 + (.m | tonumber) * 60)) end;
    def common($kind; $id): {schema: 1, source: "gitlab", source_id: $id, kind: $kind, repository: $repository, observed: (now | floor)};
    def https: if . != null and startswith("https://") then . else "" end;'

# What a squash or a merge left in the target branch: GitLab names one, the other or both.
pulls='.[] | select(.sha != null) | common("pull"; "merge-request/\(.iid)") + {
    state: (if .state == "opened" or .state == "locked" then "open" else .state end), name: "\(.iid)", commit: .sha,
    merge_commit: (.merge_commit_sha // .squash_commit_sha // ""), target: .target_branch, url: (.web_url | https), at: (.updated_at | seconds)}'
releases='.[] | select(.commit.id != null and .released_at != null) | common("release"; "release/\(.tag_name)") + {
    state: "observed", name: .tag_name, commit: .commit.id, url: (._links.self | https), at: (.released_at | seconds)}'
deployments='.[] | select(.sha != null) | common("deployment"; "deployment/\(.id)") + {
    state: ({success: "succeeded", failed: "failed", canceled: "cancelled", running: "running"}[.status] // "pending"),
    name: "\(.id)", commit: .sha, environment: .environment.name, url: (.deployable.web_url | https), at: (.updated_at | seconds)}'

failed=0
ask() {
    if said=$(glab api "projects/$project/$1" </dev/null); then
        printf '%s' "$said" | jq -c --arg repository "$repository" "$common $2" || failed=1
    else
        echo "$repository: GitLab did not answer about its ${1%%\?*}" >&2
        failed=1
    fi
}
for repository in "$@"; do
    case "$repository" in
        /* | */ | -* | *..* | *[!A-Za-z0-9_./-]*) echo "$repository: not GROUP/NAME" >&2; failed=1; continue ;;
        */*) ;;
        *) echo "$repository: not GROUP/NAME" >&2; failed=1; continue ;;
    esac
    project=$(printf '%s' "$repository" | sed 's#/#%2F#g')
    ask "merge_requests?order_by=updated_at&sort=desc&per_page=50" "$pulls"
    ask "releases?per_page=10" "$releases"
    ask "deployments?order_by=updated_at&sort=desc&per_page=30" "$deployments"
done
exit "$failed"
