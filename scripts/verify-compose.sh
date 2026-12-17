#!/bin/sh
# Run on a disposable local Docker context, with a native Linux CLI and no real model keys.
set -eu
umask 077
cli=${1:-zhifu}
work=$(mktemp -d)
export ZHIFU_HOME="$work/profile" POSTGRES_PASSWORD="$(openssl rand -hex 20)" ZHIFU_ADMIN_PASSWORD="$(openssl rand -hex 20)"
export DEEPSEEK_API_KEY="" DEEPSEEK_BASE_URL="https://api.deepseek.com"
export ZHIFU_BIND="127.0.0.1:${ZHIFU_TEST_PORT:-18304}"
project=zhifu-check-$(openssl rand -hex 6)
export COMPOSE_PROJECT_NAME="$project"
cleanup(){
 for p in "$project" "$project-copy"; do
   docker compose -p "$p" down -v --rmi local >/dev/null || true
   if docker image inspect "$p-app:latest" >/dev/null 2>&1; then
     docker image rm "$p-app:latest" >/dev/null || true
   fi
 done
 case "$work" in /tmp/*) rm -rf -- "$work";; esac
}
trap cleanup EXIT
docker compose config -q
docker compose up -d --build --wait
url="http://$ZHIFU_BIND"
curl -fsS --retry 10 --retry-all-errors --retry-delay 1 "$url/health"
curl -fsS "$url/" | grep -q '<html'
"$cli" init >/dev/null
printf '%s\n' "$ZHIFU_ADMIN_PASSWORD" | "$cli" sync login --server "$url" --username admin --password-stdin >/dev/null
printf '研究原始文件\000' > "$work/source.bin"
printf 'PRIVATE_SENTINEL' | "$cli" capture --title '实验记录' --attach "$work/source.bin" >/dev/null
"$cli" sync run
printf '%s' '{"project":"suite","kind":"experiment","run":"verify-01","title":"对照实验","summary":"基准受测量开销影响。","status":"待复核"}' | "$cli" research add >/dev/null
"$cli" exchange allow --project suite >/dev/null
"$cli" exchange run --project suite | grep -Fq '"pushed":1'
"$cli" admin stats
"$cli" admin pause >/dev/null
"$cli" admin resume >/dev/null
"$cli" admin invite >/dev/null
snapshot=$(sh scripts/backup.sh "$work/export")
docker compose stop app
if sh scripts/restore.sh "$snapshot"; then echo "Non-empty database was overwritten" >&2; exit 1; fi
export COMPOSE_PROJECT_NAME="$project-copy"
sh scripts/restore.sh "$snapshot"
docker tag "$project-app:latest" "$project-copy-app:latest"
docker compose up -d --no-build --wait
curl -fsS --retry 10 --retry-all-errors --retry-delay 1 "$url/health"
"$cli" sync recover --to "$work/recovered"
export ZHIFU_HOME="$work/recovered"
"$cli" sync login --server "$url" --username admin --password-stdin >/dev/null <<EOF
$ZHIFU_ADMIN_PASSWORD
EOF
"$cli" exchange allow --project suite >/dev/null
"$cli" exchange run --project suite | grep -Fq '"pulled":1'
"$cli" research overview | grep -q '对照实验'
"$cli" search PRIVATE_SENTINEL --kind source | grep -q '实验记录'
"$cli" doctor | grep -Fq '"issues":[]'
obj=$("$cli" object "$(sha256sum "$work/source.bin" | cut -d' ' -f1)" | python3 -c 'import sys,json;print(json.load(sys.stdin)["path"])')
cmp "$obj" "$work/source.bin"
echo 'PASS UI, login, admin, database snapshot, research summary and attachment recovery, non-empty database guard'
