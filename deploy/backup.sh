#!/usr/bin/env bash
# Backs up the Keystead server's data, one SQLite database in the keystead-data volume, with
# the compose.yaml and .env it runs with. When the server is running and supports online
# snapshots (`keystead-server backup`), the copy is taken via SQLite `VACUUM INTO` without
# stopping the server or dropping active sessions; otherwise the server stops briefly for a
# cold copy and starts again. Run it from anywhere, on the machine the server runs on:
#
#   deploy/backup.sh                       # into deploy/backups
#   deploy/backup.sh /srv/keystead-backups # or another folder
#   deploy/backup.sh --keep 14 /srv/keystead-backups   # then delete all but the newest 14
#
# Each backup is a folder named for when it was made and the server version, readable only
# by you:
#
#   keystead-2026-12-02T141500Z-0.23.0/
#       db_dump.tgz     the database
#       compose.yaml
#       .env            if there's an .env
#
# The database reveals no passwords, but it's everything the server knows: copy the folder
# somewhere else too. ./restore.sh puts the database back.
set -euo pipefail

usage() {
    sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'
    exit "${1:-0}"
}

keep=""
dir=""
while [ $# -gt 0 ]; do
    case "$1" in
        --keep) [ $# -ge 2 ] || { echo "backup.sh: --keep needs a number" >&2; exit 2; }
                keep="$2"; shift 2 ;;
        -h|--help) usage ;;
        -*) echo "backup.sh: unknown option $1" >&2; usage 2 >&2 ;;
        *) [ -z "$dir" ] || usage 2 >&2; dir="$1"; shift ;;
    esac
done
case "$keep" in
    "") ;;
    *[!0-9]*|0) echo "backup.sh: --keep takes a number of backups, 1 or more" >&2; exit 2 ;;
esac

# Paths given are from where it was run; the compose file is beside this script.
here="$(pwd)"
dir="${dir:-$(dirname "$0")/backups}"
case "$dir" in /*) ;; *) dir="$here/$dir" ;; esac
cd "$(dirname "$0")"

# Docker Compose, its progress shown only if it fails.
compose() {
    local out
    out="$(docker compose "$@" 2>&1)" || { echo "$out" >&2; return 1; }
}

# Pinned, as in README.md: only tar/gzip runs in it, with no network.
busybox="busybox:1.37.0@sha256:a7dbc319b1438115a207e11930dc4bb3e643dcb3ec0bdd694bb36cd8fad289ec"

# A setting from .env, if there is one.
setting() {
    if [ -f .env ]; then sed -n "s/^$1=//p" .env | tail -n 1 | tr -d "\"' "; fi
}

version="$(setting KEYSTEAD_VERSION)"
version="${version:-${KEYSTEAD_VERSION:-unknown}}"
project="$(docker compose config | sed -n 's/^name: //p' | head -n 1)"
volume="${project}_keystead-data"

if ! docker volume inspect "$volume" >/dev/null 2>&1; then
    echo "backup.sh: there's no $volume volume, so nothing to back up yet." >&2
    exit 1
fi

umask 077
mkdir -p "$dir"
if [ ! -w "$dir" ]; then
    echo "backup.sh: can't write to $dir" >&2
    exit 1
fi
name="keystead-$(date -u +%Y-%m-%dT%H%M%SZ)-$version"
# Made under another name, and given its own once it's all there: a backup's folder is
# never half of one.
partial="$dir/.$name.partial"
snapshot=".keystead-backup-$$.sqlite"

running=false
if docker compose ps --status running --services 2>/dev/null | grep -qx server; then
    running=true
fi
stopped_for_copy=false
has_snapshot=false

cleanup_snapshot() {
    if $has_snapshot; then
        docker run --rm --network none -v "$volume":/data "$busybox" rm -f "/data/$snapshot" >/dev/null 2>&1 || true
        has_snapshot=false
    fi
}

finish() {
    cleanup_snapshot
    rm -rf "$partial"
    if $stopped_for_copy; then compose start server; fi
}
trap finish EXIT

mkdir "$partial"
cp compose.yaml "$partial/compose.yaml"
if [ -f .env ]; then cp .env "$partial/.env"; fi

if $running && docker compose exec -T server /usr/local/bin/keystead-server backup "/data/$snapshot" >/dev/null 2>&1; then
    has_snapshot=true
    docker run --rm --network none -v "$volume":/data:ro "$busybox" sh -c \
        "ln -s '/data/$snapshot' /tmp/keystead.sqlite && tar chf - -C /tmp ./keystead.sqlite | gzip -1" \
        >"$partial/db_dump.tgz"
    cleanup_snapshot
else
    if $running; then
        echo "Stopping the server for the copy..."
        compose stop server
        stopped_for_copy=true
    fi
    # Written here, by you, rather than inside the container, so the file is yours.
    docker run --rm --network none -v "$volume":/data:ro "$busybox" sh -c \
        'tar cf - -C /data . | gzip -1' >"$partial/db_dump.tgz"
fi

# Read to the end: grep -q stopping early would fail the pipe.
if ! tar tzf "$partial/db_dump.tgz" | grep -x './keystead.sqlite' >/dev/null; then
    echo "backup.sh: the copy has no keystead.sqlite in it; nothing was kept." >&2
    exit 1
fi
mv "$partial" "$dir/$name"
if $stopped_for_copy; then
    compose start server
    stopped_for_copy=false
    echo "Server started again."
fi
trap - EXIT

echo "Backed up to $dir/$name:"
echo "  db_dump.tgz ($(du -h "$dir/$name/db_dump.tgz" | cut -f 1 | tr -d ' '))"
echo "  compose.yaml"
if [ -f "$dir/$name/.env" ]; then echo "  .env"; fi
echo "Copy the folder somewhere else too, such as your Mac, with scp -r."

if [ -n "$keep" ]; then
    # Newest first by name, which starts with the time; all after the first $keep go.
    old="$(ls -1 "$dir" | { grep -E '^keystead-[0-9-]+T[0-9]+Z-[^/]+$' || true; } | sort -r | awk -v keep="$keep" 'NR > keep')"
    for folder in $old; do
        if [ -f "$dir/$folder/db_dump.tgz" ]; then
            rm -rf "${dir:?}/$folder"
            echo "Deleted the older backup $folder."
        fi
    done
fi
