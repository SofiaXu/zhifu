#!/bin/sh
set -eu
dir=${1:?specify the snapshot directory}
(cd "$dir" && sha256sum -c SHA256SUMS)
test -z "$(docker compose ps -q --status running app)" || { echo 'Stop the app before restoring' >&2; exit 1; }
docker compose up -d --wait db
count=$(docker compose exec -T db psql -X -U zhifu -d zhifu -Atc "SELECT count(*) FROM pg_catalog.pg_tables WHERE schemaname='public'")
test "$count" = 0 || { echo 'Refusing to overwrite an existing database' >&2; exit 1; }
docker compose exec -T db pg_restore -U zhifu -d zhifu --no-owner --exit-on-error --single-transaction < "$dir/database.dump"
echo 'Restored. Check the environment and run docker compose up -d.'
