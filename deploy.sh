#!/usr/bin/env bash
# Build the API image from the committed HEAD and switch production to it.
#
#   ./deploy.sh            API only (the usual case)
#   ./deploy.sh --worker   also build the Writing Atlas worker image, in
#                          parallel. Needed when workers/writing_atlas or the
#                          Atlas Rust code changes. Switching the worker on the
#                          VM stays manual: see ops/writing-atlas/README.md.
#
# Only committed code ships: the build uses `git archive HEAD`, never the
# working tree. The VM's deploy-api-pilot.sh keeps the previous image as a
# rollback and restores it if the new API does not become healthy.
set -euo pipefail

readonly PROJECT=ppdc-infra ZONE=europe-west9-a VM=matieregrise-server
readonly REMOTE_DEPLOY=/home/mathieu/writing-atlas-pilot/deploy-api-pilot.sh

worker=false
case "${1:-}" in
    "") ;;
    --worker) worker=true ;;
    *) echo "Usage: $0 [--worker]" >&2; exit 2 ;;
esac

cd "$(git rev-parse --show-toplevel)"
commit="$(git rev-parse --verify HEAD)"
tag="atlas-$(git rev-parse --short=12 "$commit")"
git diff --quiet HEAD -- || echo "Note: uncommitted changes are not deployed." >&2
git merge-base --is-ancestor "$commit" origin/main 2>/dev/null \
    || echo "Note: $tag is not on origin/main yet." >&2

source_dir="$(mktemp -d)"
trap 'rm -rf "$source_dir"' EXIT
git archive "$commit" | tar -x -C "$source_dir"

build() { # config, log name
    gcloud builds submit "$source_dir" --project "$PROJECT" --config "$source_dir/$1" \
        --substitutions "_RELEASE_TAG=$tag" --suppress-logs --format 'value(id)' >"$source_dir/$2.log" 2>&1
}

start=$SECONDS
echo "Building $tag ..."
build cloudbuild.yaml api &
api_build=$!
if $worker; then
    build ops/writing-atlas/cloudbuild.yml worker &
    worker_build=$!
fi
if ! wait "$api_build"; then
    cat "$source_dir/api.log" >&2
    exit 1
fi
echo "API image built in $((SECONDS - start))s."

attempt=1
while :; do
    status=0
    gcloud compute ssh "$VM" --project "$PROJECT" --zone "$ZONE" \
        --ssh-flag="-o ServerAliveInterval=15" --ssh-flag="-o ServerAliveCountMax=8" \
        --command "sudo -n -u mathieu bash $REMOTE_DEPLOY $tag" || status=$?
    (( status == 0 )) && break
    # 255 is a lost SSH connection; the remote switch is idempotent, so retry.
    # Any other code is the switch failing (it has already rolled back).
    if (( status != 255 || attempt >= 3 )); then
        echo "Remote deployment failed (exit $status)." >&2
        exit 1
    fi
    attempt=$((attempt + 1))
    sleep 5
done
echo "Deployed $tag in $((SECONDS - start))s."

if $worker; then
    if ! wait "$worker_build"; then
        cat "$source_dir/worker.log" >&2
        exit 1
    fi
    echo "Worker image eu.gcr.io/$PROJECT/ppdc-writing-atlas:$tag is built (not switched)."
fi
