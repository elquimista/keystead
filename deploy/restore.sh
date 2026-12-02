#!/usr/bin/env bash
# Puts back the database from a backup made by ./backup.sh, its db_dump.tgz, replacing
# everything the server has now; compose.yaml and .env are left as they are. It asks first,
# and keeps the database it replaces in deploy/backups, so a wrong choice can be put back
# the same way. Also restores onto a new machine before its first start: clone the
# repository, set up deploy/.env, then run this. Run it on the machine the server runs on:
#
#   deploy/restore.sh backups/keystead-2026-12-02T141500Z-0.23.0     # the backup's folder
#   deploy/restore.sh --yes backups/keystead-2026-12-02T141500Z-0.23.0   # without asking
#
# The server then knows nothing of what changed after the backup was made: see Backups in
# README.md for what that means for the apps.
set -euo pipefail

usage() {
    sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'
    exit "${1:-0}"
}

yes=false
file=""
while [ $# -gt 0 ]; do
    case "$1" in
        --yes) yes=true; shift ;;
        -h|--help) usage ;;
        -*) echo "restore.sh: unknown option $1" >&2; usage 2 >&2 ;;
        *) [ -z "$file" ] || usage 2 >&2; file="$1"; shift ;;
    esac
done
[ -n "$file" ] || usage 2 >&2

# Paths given are from where it was run; the compose file is beside this script.
case "$file" in /*) ;; *) file="$(pwd)/$file" ;; esac
# A backup's folder, or the database file in it.
if [ -d "$file" ]; then file="${file%/}/db_dump.tgz"; fi
if [ "$(basename "$file")" = db_dump.tgz ]; then
    backup="$(basename "$(dirname "$file")")"
else
    backup="$(basename "$file")"
fi
cd "$(dirname "$0")"

# Docker Compose, its progress shown only if it fails.
compose() {
    local out
    out="$(docker compose "$@" 2>&1)" || { echo "$out" >&2; return 1; }
}

# Pinned, as in README.md: only tar runs in it, with no network.
busybox="busybox:1.37.0@sha256:a7dbc319b1438115a207e11930dc4bb3e643dcb3ec0bdd694bb36cd8fad289ec"

if [ ! -f "$file" ] || [ ! -r "$file" ]; then
    echo "restore.sh: can't read $file" >&2
    exit 1
fi
# Read to the end: grep -q stopping early would fail the pipe.
if ! tar tzf "$file" 2>/dev/null | grep -x './keystead.sqlite' >/dev/null; then
    echo "restore.sh: $file isn't a Keystead database backup: it has no keystead.sqlite." >&2
    exit 1
fi

# A setting from .env, if there is one.
setting() {
    if [ -f .env ]; then sed -n "s/^$1=//p" .env | tail -n 1 | tr -d "\"' "; fi
}

version="$(setting KEYSTEAD_VERSION)"
version="${version:-${KEYSTEAD_VERSION:-unknown}}"
port="$(setting KEYSTEAD_PORT)"
port="${port:-${KEYSTEAD_PORT:-8080}}"
project="$(docker compose config | sed -n 's/^name: //p' | head -n 1)"
volume="${project}_keystead-data"
made_with="$(printf '%s' "${backup%.tgz}" | sed -n 's/^keystead-.*Z-\(.*\)$/\1/p')"

echo "This replaces everything the Keystead server has now with the database from $backup."
if [ -n "$made_with" ] && [ "$made_with" != "$version" ]; then
    echo "It was made with server $made_with, and .env runs $version. A newer server upgrades"
    echo "it as it starts; an older one may not open a backup made by a newer one."
fi
if ! $yes; then
    read -r -p 'Type "restore" to go on: ' answer || answer=""
    if [ "$answer" != "restore" ]; then
        echo "Nothing was changed."
        exit 1
    fi
fi


running=false
if docker compose ps --status running --services 2>/dev/null | grep -qx server; then
    running=true
fi
replacing=false
kept=""
finish() {
    if [ -n "$kept" ]; then rm -rf "$kept.partial"; fi
    if $replacing; then
        # Not on half of a backup: better stopped, with the way back said.
        echo "restore.sh: restoring stopped partway, so the server was left stopped." >&2
        if [ -n "$kept" ]; then
            echo "What was there before is in deploy/$kept: restore that with ./restore.sh." >&2
        fi
    elif $running; then
        compose start server
    fi
}
trap finish EXIT

# On a new machine, the volume as Docker Compose makes it, so it's the server's from the start.
if ! docker volume inspect "$volume" >/dev/null 2>&1; then
    compose up --no-start server
fi

if $running; then
    echo "Stopping the server..."
    compose stop server
fi

# The database there now, kept as ./backup.sh keeps one, and checked before anything is
# replaced: if it can't be kept, nothing is.
if docker run --rm --network none -v "$volume":/data:ro "$busybox" test -e /data/keystead.sqlite; then
    umask 077
    kept="backups/keystead-$(date -u +%Y-%m-%dT%H%M%SZ)-$version"
    mkdir -p "$kept.partial"
    docker run --rm --network none -v "$volume":/data:ro "$busybox" tar czf - -C /data . \
        >"$kept.partial/db_dump.tgz"
    if ! tar tzf "$kept.partial/db_dump.tgz" | grep -x './keystead.sqlite' >/dev/null; then
        echo "restore.sh: couldn't keep a copy of what's there now, so nothing was changed." >&2
        exit 1
    fi
    mv "$kept.partial" "$kept"
    echo "Kept what was there in deploy/$kept."
fi

replacing=true
docker run --rm -i --network none -v "$volume":/data "$busybox" sh -c \
    'rm -rf /data/* /data/.[!.]* /data/..?* && tar xzf - -C /data && chown -R 65532:65532 /data' \
    <"$file"
replacing=false
echo "Restored the database from $backup."

trap - EXIT
if $running; then
    compose start server
    if ! command -v curl >/dev/null; then
        echo "Server started again."
        exit 0
    fi
    # The server opens the database as it starts: once it answers, the backup is in use.
    for _ in $(seq 1 30); do
        if curl -fsS "http://127.0.0.1:$port/v1/health" >/dev/null 2>&1; then
            echo "The server is running on it."
            exit 0
        fi
        sleep 1
    done
    echo "restore.sh: the server hasn't answered on port $port yet; see docker compose logs server." >&2
    exit 1
else
    echo "Start the server from deploy/ with: docker compose up -d"
fi
