#!/usr/bin/env bash

set -euo pipefail

readonly DEPLOY_PROJECT="ppdc-infra"
readonly DEPLOY_ZONE="europe-west9-a"
readonly DEPLOY_VM="matieregrise-server"
readonly DEPLOY_IMAGE="eu.gcr.io/ppdc-infra/ppdc-backend-api:latest"
readonly DEPLOY_COMPOSE_FILE="/home/mathieu/docker-compose.yml"
readonly DEPLOY_MAX_ATTEMPTS=3

gcloud builds submit --config=cloudbuild.yaml

run_remote_deploy() {
  gcloud compute ssh "$DEPLOY_VM" \
    --project "$DEPLOY_PROJECT" \
    --zone "$DEPLOY_ZONE" \
    --ssh-flag="-o ServerAliveInterval=15" \
    --ssh-flag="-o ServerAliveCountMax=8" \
    --command "set -eu
docker pull '$DEPLOY_IMAGE'
docker compose -f '$DEPLOY_COMPOSE_FILE' up -d
docker compose -f '$DEPLOY_COMPOSE_FILE' ps
# Old-image cleanup is useful but must not turn a successful restart into a failed deployment.
docker images '$DEPLOY_IMAGE' --format '{{.ID}}' | awk '!seen[\$0]++' | tail -n +6 | xargs -r docker rmi || true"
}

attempt=1
until run_remote_deploy; do
  if (( attempt >= DEPLOY_MAX_ATTEMPTS )); then
    echo "Remote deployment failed after $attempt attempts." >&2
    exit 1
  fi

  echo "SSH connection failed; retrying the idempotent remote deployment ($attempt/$DEPLOY_MAX_ATTEMPTS)..." >&2
  attempt=$((attempt + 1))
  sleep 5
done
