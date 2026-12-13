#!/bin/sh
# Nightly backup: pg_dump → restic (dump + images + .env.prod) → retention.
# Runs inside the `backup` compose service; see deploy/BACKUP.md.
set -eu

fail() {
    echo "backup failed: $*" >&2
    if [ -n "${BACKUP_NOTIFY_URL:-}" ]; then
        curl -fsS -m 10 -X POST -H "Title: Foodly backup failed" \
            -d "Foodly backup failed: $*" "$BACKUP_NOTIFY_URL" >/dev/null 2>&1 \
            || echo "could not reach BACKUP_NOTIFY_URL" >&2
    fi
    exit 1
}

# Validate everything before touching the repository, so a misconfiguration
# never leaves a partial upload behind.
missing=""
for var in RESTIC_REPOSITORY RESTIC_PASSWORD AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY \
    POSTGRES_USER POSTGRES_PASSWORD POSTGRES_DB; do
    eval "value=\${$var:-}"
    [ -n "$value" ] || missing="$missing $var"
done
[ -z "$missing" ] || fail "missing required variable(s):$missing (set them in .env.prod)"

PGHOST="${PGHOST:-postgres}"
IMAGES_DIR="${IMAGES_DIR:-/data/images}"
ENV_FILE="${ENV_FILE:-/backup/env/.env.prod}"
DUMP_DIR="${DUMP_DIR:-/backup/dump}"
[ -d "$IMAGES_DIR" ] || fail "images directory $IMAGES_DIR not found"
[ -f "$ENV_FILE" ] || fail "env file $ENV_FILE not found"

mkdir -p "$DUMP_DIR"
DUMP="$DUMP_DIR/foodly.dump"
trap 'rm -f "$DUMP"' EXIT

echo "==> pg_dump $POSTGRES_DB@$PGHOST"
PGPASSWORD="$POSTGRES_PASSWORD" pg_dump -h "$PGHOST" -U "$POSTGRES_USER" -d "$POSTGRES_DB" \
    --format=custom --file="$DUMP" || fail "pg_dump exited with $?"

echo "==> restic backup"
restic backup --host foodly --tag foodly "$DUMP" "$IMAGES_DIR" "$ENV_FILE" \
    || fail "restic backup exited with $?"

echo "==> restic forget --prune"
restic forget --host foodly --tag foodly \
    --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune \
    || fail "restic forget exited with $?"

echo "==> done"
restic snapshots --host foodly --latest 1
