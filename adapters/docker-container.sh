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

# The megabytes in a figure like `12.5MiB`, `1.2GiB` or `800KiB` (docker), or `1.2GB`, `350MB` or
# `800kB` (podman). A figure in a unit this does not know is no figure: nothing is printed.
megabytes() {
    awk -v figure="$1" 'BEGIN {
        value = figure + 0
        unit = figure
        sub(/^[0-9.]+/, "", unit)
        if (unit == "GiB") value *= 1024
        else if (unit == "MiB") value *= 1
        else if (unit == "KiB") value /= 1024
        else if (unit == "GB") value *= 953.674
        else if (unit == "MB") value *= 0.953674
        else if (unit == "kB" || unit == "KB") value /= 1048.576
        else if (unit == "B") value /= 1048576
        else exit 1
        printf "%d\n", value
    }'
}

# The label that says which run registered the container, or failure when it is not there.
label_of() {
    "$docker" inspect --type container --format '{{ index .Config.Labels "forjen.token" }}' "$1" 2>/dev/null
}

case "${1:-}" in
    probe)
        plain "$name"
        label="$(label_of "$name")" || {
            # Not there, or the daemon did not answer: only the first is "gone".
            "$docker" version >/dev/null 2>&1 || exit 1
            exit 3
        }
        [ -n "$token" ] && [ "$label" = "$token" ]
        ;;
    release)
        plain "$name"
        # Looked at again here, by its identifier: a container that took the name since the probe is not removed.
        id="$("$docker" inspect --type container --format '{{ .Id }}' "$name" 2>/dev/null)" || exit 1
        [ -n "$token" ] && [ "$(label_of "$id")" = "$token" ] || {
            echo "docker-container: '$name' does not carry this run's token: left alone" >&2
            exit 1
        }
        "$docker" rm --force --volumes "$id" >/dev/null
        ;;
    usage)
        plain "$name"
        # What its processes hold, which is memory. The writable layer and its volumes are not measured
        # here: `docker ps --size` walks the whole layer and can take longer than the engine waits.
        printf 'memory %s\n' "$(megabytes "$("$docker" stats --no-stream --format '{{.MemUsage}}' "$name" | awk '{print $1}')")"
        ;;
    list)
        "$docker" ps --all --filter label=forjen.token --format '{{.Names}}'
        ;;
    *)
        echo "usage: docker-container.sh probe|release|usage|list" >&2
        exit 2
        ;;
esac
