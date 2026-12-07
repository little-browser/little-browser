#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Deploys the sync store's Lambda build to Little Browser's store: `deploy.sh dev` (CI, on main)
# or `deploy.sh prod` (CI, on sync-store-v* tags). The zips come from the sync-store-lambda job
# (target/lambda/<function>/bootstrap.zip).
#
# For each function, cleanup first: upload the code as a new version, wait until it is active,
# then point the `live` alias, which the function URL and the stream use, at it. Nothing here
# touches concurrency, so a deploy never restarts a store that its spending cap stopped.
#
# CI/CD variables (from the infrastructure repository): LB_SYNC_<ENV>_REGION,
# LB_SYNC_<ENV>_STORE_FUNCTION and LB_SYNC_<ENV>_CLEANUP_FUNCTION.
set -eu

case "${1:-}" in
  dev) REGION=${LB_SYNC_DEV_REGION:?} STORE=${LB_SYNC_DEV_STORE_FUNCTION:?} CLEANUP=${LB_SYNC_DEV_CLEANUP_FUNCTION:?} ;;
  prod) REGION=${LB_SYNC_PROD_REGION:?} STORE=${LB_SYNC_PROD_STORE_FUNCTION:?} CLEANUP=${LB_SYNC_PROD_CLEANUP_FUNCTION:?} ;;
  *) echo "usage: deploy.sh dev|prod" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/.."

deploy() {
  function=$1
  zip=$2
  [ -f "$zip" ] || { echo "deploy: $zip is missing" >&2; exit 1; }
  version=$(aws lambda update-function-code --function-name "$function" \
    --zip-file "fileb://$zip" --publish --region "$REGION" --query Version --output text)
  aws lambda wait published-version-active --function-name "$function" \
    --qualifier "$version" --region "$REGION"
  aws lambda update-alias --function-name "$function" --name live \
    --function-version "$version" --region "$REGION" >/dev/null
  echo "deploy: $function is now version $version"
}

deploy "$CLEANUP" target/lambda/cleanup/bootstrap.zip
deploy "$STORE" target/lambda/store/bootstrap.zip
