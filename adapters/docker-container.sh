#!/bin/sh
# FORJEN resource adapter: a container a run starts (a throwaway database server, a cache, a service).
#
# A run registers the container (`forjen resource register --kind container --name NAME --memory-mb N`)
# and starts it with the token that prints as a label:
#
#     docker run -d --name NAME --label forjen.token=TOKEN ...
#
# From then on this adapter can prove the container is the one that was registered, and FORJEN removes
# it, with its anonymous volumes, when the run ends. A container without that exact label is never
# touched: not one with the same name, not one of another project, not a service that was already there.
#
# Machine configuration (config.toml in FORJEN's home):
#
#     [engine.resources.container]
#     probe = ["/path/to/docker-container.sh", "probe"]
#     release = ["/path/to/docker-container.sh", "release"]
#     usage = ["/path/to/docker-container.sh", "usage"]
#     list = ["/path/to/docker-container.sh", "list"]
#
# `list` prints every container that carries a `forjen.token` label, running or not: the ones no run
# has on its books are what `forjen engine reconcile` reports as unowned. FORJEN_DOCKER names another
# client with the same commands (`podman`).
set -eu

docker="${FORJEN_DOCKER:-docker}"
name="${FORJEN_RESOURCE_NAME:-}"
token="${FORJEN_RESOURCE_TOKEN:-}"

plain() {
    case "$1" in
        "" | -* | *[!A-Za-z0-9_.-]*) echo "docker-container: refusing the name '$1'" >&2; exit 2 ;;
    esac
}

# The megabytes in a figure like `12.5MiB`, `1.2GiB` or `800KiB`.
megabytes() {
    awk -v figure="$1" 'BEGIN {
        value = figure + 0
        if (figure ~ /GiB/) value *= 1024
        else if (figure ~ /KiB/) value /= 1024
        else if (figure ~ /[0-9]B$/ && figure !~ /MiB/) value /= 1048576
        printf "%d\n", value
    }'
}

case "${1:-}" in
    probe)
        plain "$name"
        label="$("$docker" inspect --type container --format '{{ index .Config.Labels "forjen.token" }}' "$name" 2>/dev/null)" || {
            # Not there, or the daemon did not answer: only the first is "gone".
            "$docker" version >/dev/null 2>&1 || exit 1
            exit 3
        }
        [ -n "$token" ] && [ "$label" = "$token" ]
        ;;
    release)
        plain "$name"
        "$docker" rm --force --volumes "$name" >/dev/null
        ;;
    usage)
        plain "$name"
        megabytes "$("$docker" stats --no-stream --format '{{.MemUsage}}' "$name" | awk '{print $1}')"
        ;;
    list)
        "$docker" ps --all --filter label=forjen.token --format '{{.Names}}'
        ;;
    *)
        echo "usage: docker-container.sh probe|release|usage|list" >&2
        exit 2
        ;;
esac
