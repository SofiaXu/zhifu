#!/bin/sh
set -eu
umask 077
set -C
test ! -e .env || { echo '.env already exists' >&2; exit 1; }
db=$(openssl rand -hex 24)
admin=$(openssl rand -hex 16)
printf 'POSTGRES_PASSWORD=%s\nZHIFU_ADMIN_PASSWORD=%s\nDEEPSEEK_API_KEY=\nZHIFU_BIND=127.0.0.1:8080\n' "$db" "$admin" > .env
echo 'Created .env. Save the initial admin password in your password manager.'
