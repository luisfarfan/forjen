#!/bin/sh
# FORJEN resource adapter: a disposable PostgreSQL database.
#
# A run creates a database, registers it (`forjen resource register --kind postgres-database --name
# NAME --disk-mb N`) and stores the token that prints on the database itself, as its comment:
#
#     COMMENT ON DATABASE "NAME" IS 'forjen:TOKEN';
#
# From then on this adapter can prove the database is the one that was registered, and FORJEN removes
# it when the run ends, however the run ends. A database without that exact comment is never dropped.
#
# The server is reached the way `psql` reaches it: PGHOST, PGPORT, PGUSER, PGPASSFILE or PGPASSWORD,
# PGDATABASE (the maintenance database to connect to, `postgres` by default) in the environment FORJEN
# runs in. Nothing about the server is written in FORJEN's configuration, and no secret is passed on a
# command line.
#
# Machine configuration (config.toml in FORJEN's home):
#
#     [engine.resources.postgres-database]
#     probe = ["/path/to/postgres-database.sh", "probe"]
#     release = ["/path/to/postgres-database.sh", "release"]
#     usage = ["/path/to/postgres-database.sh", "usage"]
#     list = ["/path/to/postgres-database.sh", "list"]   # needs FORJEN_PG_PREFIX
#
# `list` prints every database whose name starts with FORJEN_PG_PREFIX (for example `test_`), with its
# size: the ones no run registered are what `forjen engine reconcile` reports as unowned.
set -eu

name="${FORJEN_RESOURCE_NAME:-}"
token="${FORJEN_RESOURCE_TOKEN:-}"
export PGDATABASE="${PGDATABASE:-postgres}"
export PGCONNECT_TIMEOUT="${PGCONNECT_TIMEOUT:-5}"

sql() {
    psql --no-psqlrc --quiet --tuples-only --no-align --set ON_ERROR_STOP=1 "$@"
}

# An identifier this adapter is willing to put in a statement.
plain() {
    case "$1" in
        "" | *[!A-Za-z0-9_]*) echo "postgres-database: refusing the name '$1'" >&2; exit 2 ;;
    esac
}

# The comment of the database, or nothing when there is no such database.
comment() {
    sql --set name="$name" <<'SQL'
SELECT 'found:' || coalesce(shobj_description(oid, 'pg_database'), '') FROM pg_database WHERE datname = :'name';
SQL
}

case "${1:-}" in
    probe)
        plain "$name"
        found="$(comment)"
        [ -n "$found" ] || exit 3
        [ -n "$token" ] && [ "$found" = "found:forjen:$token" ]
        ;;
    release)
        plain "$name"
        [ -n "$token" ] || exit 1
        # The statement is written by the server only for a database that carries this run's token at
        # this moment: one that took the name since the probe is not dropped. No FORCE: a database
        # someone is connected to is in use, and stays until they leave.
        sql --set name="$name" --set mark="forjen:$token" <<'SQL'
SELECT format('DROP DATABASE %I', datname) FROM pg_database WHERE datname = :'name' AND shobj_description(oid, 'pg_database') = :'mark' \gexec
SQL
        ;;
    usage)
        plain "$name"
        sql --set name="$name" <<'SQL'
SELECT pg_database_size(:'name') / 1048576;
SQL
        ;;
    list)
        prefix="${FORJEN_PG_PREFIX:?set FORJEN_PG_PREFIX to the prefix of the databases runs create}"
        plain "$prefix"
        sql --field-separator="$(printf '\t')" --set prefix="$prefix" <<'SQL'
SELECT datname, pg_database_size(datname) / 1048576 FROM pg_database
WHERE NOT datistemplate AND left(datname, length(:'prefix')) = :'prefix' ORDER BY datname;
SQL
        ;;
    *)
        echo "usage: postgres-database.sh probe|release|usage|list" >&2
        exit 2
        ;;
esac
