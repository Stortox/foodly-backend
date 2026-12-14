#!/usr/bin/env bash
# Pulls the fork's `production` branch onto this VM and redeploys the backend when it moved.
# Run by deploy/systemd/foodly-update.timer every 5 minutes (output → journal: journalctl -u foodly-update).
#
#   deploy/auto-update.sh            # deploy if origin/production changed
#   DRY_RUN=1 deploy/auto-update.sh  # only fetch and say what would happen
#
# A failed build leaves the running container alone and keeps .deployed-commit at the old SHA, so the next run tries
# again. A deploy only counts once /api/v1/health reports the new commit with status ok. No automatic rollback.
set -euo pipefail

DEPLOY_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEPLOYED_FILE="$DEPLOY_DIR/.deployed-commit"
LOCK_FILE="$DEPLOY_DIR/.auto-update.lock"
HEALTH_TIMEOUT_SECONDS="${HEALTH_TIMEOUT_SECONDS:-180}"
DRY_RUN="${DRY_RUN:-0}"

log() { printf '%s\n' "$*"; }

compose() {
  docker compose -f "$DEPLOY_DIR/docker-compose.prod.yml" --env-file "$DEPLOY_DIR/.env.prod" "$@"
}

# The health body of the running backend, empty while it isn't answering (yet).
health_body() {
  compose exec -T backend curl -sS -m 5 http://127.0.0.1:8080/api/v1/health 2>/dev/null || true
}

wait_for_health() {
  local sha="$1" deadline body
  deadline=$((SECONDS + HEALTH_TIMEOUT_SECONDS))
  while ((SECONDS < deadline)); do
    body="$(health_body)"
    if [[ "$body" == *"\"commit\":\"$sha\""* && "$body" == *'"status":"ok"'* ]]; then
      return 0
    fi
    sleep 5
  done
  log "health check did not report commit $sha with status ok within ${HEALTH_TIMEOUT_SECONDS}s (last answer: ${body:-none})"
  return 1
}

main() {
  # One run at a time; a run still building when the timer fires again just lets the new one go.
  exec 9>"$LOCK_FILE"
  if ! flock -n 9; then
    log "another update is still running, skipping"
    return 0
  fi

  cd "$DEPLOY_DIR"
  git fetch --quiet origin production
  local target deployed
  target="$(git rev-parse origin/production)"
  deployed="$(cat "$DEPLOYED_FILE" 2>/dev/null || true)"
  # Nothing to do: stay silent, the timer runs every 5 minutes.
  [[ "$target" == "$deployed" ]] && return 0

  if [[ "$DRY_RUN" == "1" ]]; then
    log "dry run: would deploy $target (running: ${deployed:-none})"
    log "dry run: git checkout --detach origin/production"
    log "dry run: FOODLY_COMMIT=$target docker compose -f docker-compose.prod.yml --env-file .env.prod build backend"
    log "dry run: docker compose ... up -d, then wait up to ${HEALTH_TIMEOUT_SECONDS}s for /api/v1/health"
    return 0
  fi

  log "deploying $target (running: ${deployed:-none})"
  git checkout --quiet --detach origin/production
  if ! FOODLY_COMMIT="$target" compose build backend; then
    log "build of $target failed; the running backend stays as it is, next run retries"
    return 1
  fi
  FOODLY_COMMIT="$target" compose up -d
  wait_for_health "$target"
  printf '%s\n' "$target" >"$DEPLOYED_FILE"
  log "deployed $target"
}

# Everything runs from main: the checkout above can replace this file, and bash reads a script while it runs.
main "$@"
exit $?
