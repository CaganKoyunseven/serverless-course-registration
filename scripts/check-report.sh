#!/usr/bin/env bash
# T13: waits for the next report written by the scheduled workflow and prints it.
#
#   scripts/check-report.sh [semester]
#
# Needs AWS credentials (set AWS_PROFILE yourself). Environment: STACK (default
# course-registration). Waits up to seven minutes (the schedule runs every five).

set -euo pipefail

SEMESTER="${1:-2026-FALL}"
STACK="${STACK:-course-registration}"
BUCKET=$(aws cloudformation describe-stacks --stack-name "$STACK" \
  --query "Stacks[0].Outputs[?OutputKey=='DataBucketName'].OutputValue" --output text)
PREFIX="reports/$SEMESTER/"

list() {
  aws s3api list-objects-v2 --bucket "$BUCKET" --prefix "${PREFIX}report-" \
    --query 'Contents[].Key' --output text | tr '\t' '\n' | sort
}

known=$(list || true)
echo "reports already stored: $(grep -c . <<<"$known" || true)"
echo "waiting for the next scheduled report (up to 7 minutes)..."

for _ in $(seq 1 42); do
  sleep 10
  current=$(list || true)
  new=$(comm -13 <(sort <<<"$known") <(sort <<<"$current") | grep . | tail -1 || true)
  if [[ -n "$new" ]]; then
    echo "new report: $new"
    aws s3 cp "s3://$BUCKET/$new" - | jq .
    echo "latest.json generatedAt: $(aws s3 cp "s3://$BUCKET/${PREFIX}latest.json" - | jq -r .generatedAt)"
    exit 0
  fi
done
echo "no new report within seven minutes" >&2
exit 1
