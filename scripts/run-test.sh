#!/usr/bin/env bash
# Runs one mandatory test scenario against the deployed stack.
#
#   scripts/run-test.sh T4
#
# For every input file in tests/<test>/ (numbered, run in order) the script:
#   1. replaces {{RUN}} with a unique number (so a test can be repeated),
#   2. uploads the file to incoming/ in the data bucket,
#   3. waits for the workflow execution that the upload started,
#   4. prints the execution result, the stored registration record and the
#      before/after values of the section counters and the student's credits.
#
# Needs: AWS CLI, jq, and AWS credentials (set AWS_PROFILE yourself).
# Environment: STACK (default course-registration).
# Tests change the data. To start from the seed state again, run
# `cargo run -p seed -- --reset` first.

set -euo pipefail

TEST="${1:-}"
STACK="${STACK:-course-registration}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIR="$ROOT/tests/$TEST"

if [[ -z "$TEST" || ! -d "$DIR" ]]; then
  echo "usage: scripts/run-test.sh T1..T12" >&2
  exit 1
fi

output() {
  aws cloudformation describe-stacks --stack-name "$STACK" \
    --query "Stacks[0].Outputs[?OutputKey=='$1'].OutputValue" --output text
}

BUCKET=$(output DataBucketName)
MACHINE=$(output RegistrationWorkflowArn)
REGISTRATIONS=$(output RegistrationsTableName)
SECTIONS=$(output SectionsTableName)
SEMESTERS=$(output StudentSemestersTableName)
RUN=$(date +%d%H%M%S)

newest_execution() {
  aws stepfunctions list-executions --state-machine-arn "$MACHINE" --max-results 1 \
    --query 'executions[0].[executionArn,status,name]' --output text
}

section_count() { # course section semester
  aws dynamodb get-item --table-name "$SECTIONS" \
    --key "{\"courseId\":{\"S\":\"$1\"},\"sectionKey\":{\"S\":\"$3#$2\"}}" \
    --query 'Item.enrolledCount.N' --output text
}

student_credits() { # student semester
  local value
  value=$(aws dynamodb get-item --table-name "$SEMESTERS" \
    --key "{\"studentId\":{\"S\":\"$1\"},\"semester\":{\"S\":\"$2\"}}" \
    --query 'Item.registeredCredits.N' --output text)
  [[ "$value" == "None" ]] && value=0
  echo "$value"
}

# Prints "SE4458-01=1 SE3310-01=0 ... credits=3" for a request file.
snapshot() {
  local file="$1" line="" course section
  while read -r course section; do
    line+="$course-$section=$(section_count "$course" "$section" "$(jq -r .semester "$file")") "
  done < <(jq -r '.courses[] | "\(.courseId) \(.sectionId)"' "$file")
  echo "${line}credits=$(student_credits "$(jq -r .studentId "$file")" "$(jq -r .semester "$file")")"
}

echo "== $TEST (run $RUN)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

for input in "$DIR"/[0-9]*.json; do
  name=$(basename "$input")
  key="incoming/$TEST-$RUN-$name"
  file="$TMP/$name"
  sed "s/{{RUN}}/$RUN/g" "$input" > "$file"

  # Files whose name contains "invalid" are not stored under their own
  # registrationId but under INVALID#<s3 key>.
  if [[ "$name" == *invalid* ]]; then
    id="INVALID#$key"
    before="(not applicable)"
  else
    id=$(jq -r .registrationId "$file")
    before=$(snapshot "$file")
  fi

  previous=$(newest_execution | cut -f1)
  aws s3 cp "$file" "s3://$BUCKET/$key" --only-show-errors

  execution=""
  for _ in $(seq 1 60); do
    sleep 2
    execution=$(newest_execution)
    arn=$(cut -f1 <<<"$execution")
    status=$(cut -f2 <<<"$execution")
    if [[ "$arn" != "$previous" && "$status" != "RUNNING" ]]; then break; fi
  done

  echo
  echo "--- $name  (registration $id)"
  echo "execution : $(cut -f3 <<<"$execution") -> $(cut -f2 <<<"$execution")"
  aws dynamodb get-item --table-name "$REGISTRATIONS" --key "{\"registrationId\":{\"S\":\"$id\"}}" \
    --query 'Item' --output json \
    | jq -c '{status: .status.S, rejectionReason: .rejectionReason.S, notificationStatus: .notificationStatus.S,
              duplicateAttempts: .duplicateAttempts.N, failedStep: .failedStep.S,
              items: [(.items.L // [])[] | .M | "\(.courseId.S)-\(.sectionId.S) \(.status.S) \(.reason.S // "")"]}
             | with_entries(select(.value != null and .value != []))'
  if [[ "$name" != *invalid* ]]; then
    echo "before    : $before"
    echo "after     : $(snapshot "$file")"
  fi
done
