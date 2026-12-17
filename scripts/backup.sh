#!/bin/sh
# Private attachment chunks, revisions, accounts, jobs and team knowledge share one transaction snapshot.
set -eu
umask 077
root=${1:?specify a backup directory outside the project}
dest="$root/zhifu-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$root"
mkdir "$dest"
docker compose exec -T db pg_dump -U zhifu -d zhifu -Fc --no-owner > "$dest/database.dump"
docker compose exec -T db pg_restore -l < "$dest/database.dump" >/dev/null
(cd "$dest" && sha256sum database.dump > SHA256SUMS)
printf '%s\n' "$dest"
