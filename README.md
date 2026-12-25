# Serverless University Course Registration System

SE 4458 — Software for Large Scale Systems, Assignment 3 (Group B)

Author: Çağan Koyunseven

An event-driven, serverless course registration system on AWS. A registration request is a JSON file uploaded to Amazon S3. The upload starts an AWS Step Functions workflow through Amazon EventBridge. The workflow validates the request, checks eligibility, tuition, prerequisites, capacity, timetable conflicts and the credit limit, approves or rejects every course, updates the enrolment data in Amazon DynamoDB, stores the result and sends a simulated notification. A second workflow, started every five minutes by EventBridge Scheduler, writes a summary report to S3.

All student, course and academic data in this repository is fictional.

## Contents

1. [Application overview](#1-application-overview)
2. [System architecture](#2-system-architecture)
3. [Workflow descriptions](#3-workflow-descriptions)
4. [Database design and selection](#4-database-design-and-selection)
5. [Business assumptions and design decisions](#5-business-assumptions-and-design-decisions)
6. [Deployment and configuration](#6-deployment-and-configuration)
7. [Tests](#7-tests)
8. [Architecture and scalability questions](#8-architecture-and-scalability-questions)
9. [Known limitations](#9-known-limitations)
10. [Repository layout](#10-repository-layout)
11. [License](#11-license)

---

## 1. Application overview

| Item | Value |
|---|---|
| Trigger | A JSON file uploaded to `incoming/` in the S3 bucket |
| Orchestration | AWS Step Functions, **Standard** workflows (registration and report) |
| Compute | 11 AWS Lambda functions written in **Rust** (`provided.al2023`, `arm64`, 128 MB, 10 s timeout) |
| Database | Amazon DynamoDB, on-demand capacity, 8 tables |
| Scheduling | EventBridge Scheduler, `rate(5 minutes)` |
| Infrastructure as code | AWS SAM (`template.yaml`); everything in AWS comes from this template |
| Region | `eu-central-1` (Frankfurt) |
| Monitoring | CloudWatch Logs (Lambda logs, Step Functions execution logging at level `ALL`), Step Functions execution history |

Request format (the assignment's example):

```json
{
  "registrationId": "REG-1001",
  "studentId": "STU-101",
  "semester": "2026-FALL",
  "courses": [
    { "courseId": "SE4458", "sectionId": "01" },
    { "courseId": "SE3355", "sectionId": "02" },
    { "courseId": "SE4402", "sectionId": "01" }
  ]
}
```

A request ends in one of five states: `APPROVED` (all courses approved), `PARTIALLY_APPROVED` (some courses approved), `REJECTED` (no course approved, or the whole request was refused), `FAILED` (a technical failure) and, while it is running, `PROCESSING`.

## 2. System architecture

![Architecture diagram](architecture/architecture.png)

The draw.io source of the diagram is [`architecture/architecture.drawio`](architecture/architecture.drawio). The same flow in short form:

```
samples/*.json ──upload──► S3 bucket  incoming/*.json
                               │  (EventBridge notifications enabled)
                               ▼
                    EventBridge rule
                    (aws.s3 · Object Created · this bucket · key incoming/*.json)
                               │
                               ▼
              Step Functions: RegistrationWorkflow (Standard)
                │   Lambda functions  ◄──►  DynamoDB tables
                ▼
        result stored in Registrations + simulated notification

EventBridge Scheduler  rate(5 minutes)
                               │
                               ▼
              Step Functions: ReportWorkflow (Standard)
                │   build_report Lambda  ◄──  DynamoDB (two GSIs)
                ▼
        S3  reports/<semester>/report-<timestamp>.json  and  latest.json
```

Components:

- **One S3 bucket, two prefixes.** `incoming/` holds registration requests, `reports/` holds reports. The EventBridge rule matches only `incoming/*.json`, so writing a report never starts a registration workflow (no recursion).
- **EventBridge rule** (`infra/eventbridge-rule.json`, defined in `template.yaml` as the `RegistrationUploaded` event of the registration workflow).
- **EventBridge Scheduler** (`infra/scheduler.json`, defined in `template.yaml` as the `ReportSchedule` event of the report workflow). The template parameter `ReportScheduleState` switches it between `ENABLED` and `DISABLED`.
- **Lambda functions**, one responsibility each. The shared crate `crates/common` holds the models, DynamoDB access, the pure business rules and the error type.

| Lambda | Responsibility |
|---|---|
| `load_request` | Reads the S3 object named in the event, parses the JSON and validates the structure (required fields, id format, 1–8 courses, semester equals the active semester) |
| `claim_registration` | Idempotency gate: conditional write of the registration record; a second claim of the same id only counts a duplicate attempt |
| `check_eligibility` | Student exists, status `ACTIVE`, `eligible = true` |
| `check_tuition` | Tuition status is `PAID` |
| `load_student_context` | Academic history, current-semester enrolments with schedules, registered credits, credit limit |
| `check_course` | One course (Map item): course and section exist, not completed, not already enrolled, prerequisites passed, seat available |
| `resolve_conflicts` | Whole-request pass in request order: duplicate course, timetable overlap, credit limit |
| `enroll_course` | One course (Map item): a single DynamoDB transaction that enrols the student and changes both counters |
| `finalize_registration` | Merges the course results, computes the request status, writes the registration record |
| `send_notification` | Simulated notification: builds the message, logs it, sets `notificationStatus = SENT` |
| `build_report` | Aggregates registration counts and section occupancy for the semester |

- **Least privilege.** Every Lambda has its own IAM role built from SAM policy templates (for example read-only access to the tables it only reads). The state machines may invoke only their own functions; the report workflow may write only to `reports/*`.
- **No hard-coded names.** Table and bucket names are passed to the functions as environment variables from `template.yaml`.

## 3. Workflow descriptions

### 3.1 Registration workflow (`statemachine/registration.asl.json`)

Input: the EventBridge "Object Created" event (`detail.bucket.name`, `detail.object.key`).

| # | State | Type | What happens |
|---|---|---|---|
| 1 | `LoadRequest` | Task | Reads and validates the file. `ValidationError` goes to `RecordMalformedRequest`, any other failure to `RecordLoadFailure` |
| 2 | `IsRequestValid` | Choice | Invalid request → `RecordInvalidRequest` (direct DynamoDB `PutItem`, status `REJECTED`) → **Succeed** `RequestRejected` |
| 3 | `ClaimRegistration` | Task | Idempotency gate |
| 4 | `IsDuplicate` | Choice | Duplicate → **Succeed** `DuplicateIgnored` |
| 5 | `StudentChecks` | **Parallel** | Three independent branches: `CheckEligibility`, `CheckTuition`, `LoadStudentContext` |
| 6 | `IsStudentEligible` | Choice | Not eligible → `RejectNotEligible`, outstanding tuition → `RejectTuition`; both go to `FinalizeRejected` and then to the notification |
| 7 | `EvaluateCourses` | **Map** | One `check_course` call per requested course, `MaxConcurrency` 10 |
| 8 | `ResolveConflicts` | Task | Sequential on purpose: it needs all course results together |
| 9 | `HasCoursesToEnroll` | Choice | Nothing to enrol → `NoEnrollments` → `FinalizeRegistration` |
| 10 | `EnrollCourses` | **Map** | One `enroll_course` call per accepted course, `MaxConcurrency` 1 |
| 11 | `FinalizeRegistration` | Task | Computes the status and stores the result |
| 12 | `SendNotification` | Task | Simulated notification |
| 13 | `RegistrationCompleted` | **Succeed** | |

State types used: Task, Choice, Parallel, Map, Pass, Succeed and Fail.

**Retry.** Every Lambda task retries `TransientError` and the Lambda service errors (`Lambda.ServiceException`, `Lambda.AWSLambdaException`, `Lambda.SdkClientException`, `Lambda.TooManyRequestsException`) with `IntervalSeconds` 2, `MaxAttempts` 3, `BackoffRate` 2.0 and `JitterStrategy` `FULL`. `PermanentError` and `ValidationError` are never retried.

**Catch.** Every step after the load step catches `States.ALL` and goes to a small `FailedAt<Step>` Pass state that records which step failed, then to `RecordFailure` (direct DynamoDB `UpdateItem`: status `FAILED`, error, failed step) and ends in the **Fail** state `RegistrationFailed`.

**Error contract.** Step Functions matches on the Lambda `errorType`. Every Lambda maps its errors through one shared error type in `crates/common` to exactly three names: `TransientError`, `PermanentError`, `ValidationError`. The ASL files use only these names. Throttling, timeouts and 5xx answers from AWS services are mapped to `TransientError`.

**Notification failure.** If `SendNotification` still fails after its retries, `MarkNotificationFailed` stores `notificationStatus = FAILED` and the execution ends in the Succeed state `CompletedNotificationFailed`. The registration result is not repeated or rolled back (decision D11).

**Results are kept apart.** Each state stores its result under its own key (`$.load`, `$.claim`, `$.student`, `$.checks`, `$.plan`, `$.enrolled`, `$.final`, `$.notify`) with `ResultPath`/`ResultSelector`, so no state overwrites the input of another.

**Logging.** Step Functions logging is set to `ALL` with execution data, so every state transition is visible in CloudWatch Logs as well as in the execution history.

### 3.2 Report workflow (`statemachine/report.asl.json`)

Started by EventBridge Scheduler with `{"semester": "2026-FALL"}`.

| State | Type | What happens |
|---|---|---|
| `BuildReport` | Task | `build_report` reads both global secondary indexes and returns the report (Retry, Catch → `ReportFailed`) |
| `StoreTimestampedReport` | Task | Direct S3 `PutObject` to `reports/<semester>/report-<timestamp>.json` |
| `StoreLatestReport` | Task | Direct S3 `PutObject` to `reports/<semester>/latest.json` |
| `ReportGenerated` | Succeed | |
| `ReportFailed` | Fail | |

The report contains `semester`, `generatedAt`, `totals` (`processed`, `approved`, `partiallyApproved`, `rejected`, `failed`, `processing`, `duplicateAttempts`), `sections[]` (`courseId`, `sectionId`, `enrolled`, `capacity`, `remaining`, `occupancyPercent`) and `fullSections[]`. If nothing was processed yet, the report is still produced with all totals 0.

## 4. Database design and selection

Amazon DynamoDB, on-demand capacity. The complete model, the indexes and the seed data are described in [`db/schema.md`](db/schema.md); the seed files are in `db/seed/`.

| Table | Key | Purpose |
|---|---|---|
| `Students` | `studentId` | Status, eligibility, tuition status, credit limit |
| `Courses` | `courseId` | Name, credits, prerequisites |
| `Sections` | `courseId` + `<semester>#<sectionId>` | Capacity, `enrolledCount`, weekly schedule |
| `AcademicHistory` | `studentId` + `courseId` | `PASSED` / `FAILED` / `IN_PROGRESS` |
| `StudentSemesters` | `studentId` + `semester` | `registeredCredits` counter |
| `Enrollments` | `studentId` + `<semester>#<courseId>` | Current enrolment with its schedule |
| `Registrations` | `registrationId` | Request, per-course results, status, notification status |
| `FaultInjection` | `<registrationId>#<step>` | Attempt counter for the failure tests only |

Two global secondary indexes (`Sections.BySemester`, `Registrations.BySemester`) let the report read a whole semester with a `Query` instead of a `Scan`.

**Why DynamoDB.** All access patterns are known and key-based (one student, one course, one registration), so no joins are needed. Conditional writes and `TransactWriteItems` give the capacity and credit guarantees without a server. On-demand capacity follows the bursty load of a registration period and costs nothing while idle. A relational database would add a connection-pool problem for hundreds of concurrent Lambda instances and would have to be provisioned for the peak.

**Consistency by construction.** The `Enrollments` key makes "one section per course per semester" a database guarantee. The two counters (`enrolledCount`, `registeredCredits`) are changed only inside one transaction with conditions (see section 8.5).

## 5. Business assumptions and design decisions

The assignment leaves several points open. Each decision below has five parts: the scenario or ambiguity, the decision, the reason, how it is implemented and its limitation.

### D1. Partial approval

- **Scenario.** A request contains several courses and only some of them can be registered.
- **Decision.** Every course is approved or rejected on its own. Request status: `APPROVED` (all approved), `PARTIALLY_APPROVED` (some approved), `REJECTED` (none approved, or the request itself was refused).
- **Reason.** A student should not lose a valid course because of an unrelated problem with another one.
- **Implementation.** `check_course` and `enroll_course` run per course in Map states; `finalize_registration` derives the status from the item results. Every item carries its own status and reason code.
- **Limitation.** A student cannot ask for an all-or-nothing registration.

### D2. Priority for timetable conflicts and the credit limit

- **Scenario.** Two requested courses overlap in time, or the total credits would exceed the limit.
- **Decision.** The request order wins. Courses are evaluated in the order of `courses[]`; a later course that overlaps an earlier accepted course (or an existing enrolment) or that would exceed the limit is rejected.
- **Reason.** It is simple, predictable and gives the student control (put the important course first).
- **Implementation.** `resolve_conflicts` walks the courses once in order and keeps a running list of accepted courses and credits. The overlap and credit logic is pure code in `crates/common` with unit tests (including boundaries such as one course ending at 11:50 and another starting at 11:50). `enroll_course` runs with `MaxConcurrency` 1 so the order is kept.
- **Limitation.** No optimisation (for example, choosing the combination that registers the most credits).

### D3. Duplicate requests

- **Scenario.** The same file is uploaded twice, or a new request contains a course the student is already enrolled in.
- **Decision.** (a) The same `registrationId` is never processed again: the original record is kept and `duplicateAttempts` is incremented. (b) A course already enrolled in this semester (from any earlier request) is rejected with `ALREADY_ENROLLED` and changes no capacity.
- **Reason.** Uploads can be repeated (retries, double clicks); the system must never enrol twice.
- **Implementation.** (a) `claim_registration` writes the record with `attribute_not_exists(registrationId)`; if it exists, only the counter is incremented and the workflow ends in `DuplicateIgnored`. (b) `check_course` rejects early and the `enroll_course` transaction rejects again with a condition on the `Enrollments` key, so even a race cannot enrol twice.
- **Limitation.** A request that ended `FAILED` and is uploaded again with the same `registrationId` is treated as a duplicate; the student must use a new id.

### D4. Prerequisites

- **Scenario.** A course has prerequisites.
- **Decision.** A prerequisite is met only if the student's academic history holds that course with status `PASSED`. `FAILED` and `IN_PROGRESS` do not count.
- **Reason.** The usual university rule. A course that is still in progress has no result yet.
- **Implementation.** `check_course` compares the course's `prerequisites` with the history loaded by `load_student_context`; the result is `PREREQUISITE_NOT_MET`.
- **Limitation.** No "co-requisite" or "minimum grade" rules.

### D5. Retaking courses

- **Scenario.** The student asks for a course they already passed or failed.
- **Decision.** A `PASSED` course cannot be registered again (`ALREADY_COMPLETED`). A `FAILED` course may be retaken.
- **Reason.** Passing twice has no use; retaking a failed course is normal.
- **Implementation.** Checked in `check_course` against the academic history.
- **Limitation.** No grade-improvement exception for passed courses.

### D6. The same course twice in one request

- **Scenario.** One request lists a course twice (same or different section).
- **Decision.** The first occurrence is evaluated; later occurrences are rejected with `DUPLICATE_COURSE_IN_REQUEST`. A student can hold only one section of a course per semester.
- **Reason.** Two sections of one course make no sense and would double the credits.
- **Implementation.** `resolve_conflicts` tracks the course ids it has accepted; the `Enrollments` key (`<semester>#<courseId>`) enforces the same rule in the database.
- **Limitation.** The student cannot swap sections inside one request.

### D7. Capacity and credit accounting

- **Scenario.** Many requests compete for the same seats, or one student sends several requests that together exceed the credit limit.
- **Decision.** Stored counters: `Sections.enrolledCount` and `StudentSemesters.registeredCredits`, changed only inside a DynamoDB transaction with conditions.
- **Reason.** Counting enrolments on every request would be slow and would not be safe under concurrency; a conditional counter is both.
- **Implementation.** `enroll_course` (section 8.5). Rejected courses never touch a counter.
- **Limitation.** The counters are redundant data; if someone edits `Enrollments` by hand, the counters must be corrected as well. The `check_course` capacity check is only an early filter; the transaction decides.

### D8. Report scope

- **Scenario.** What does the periodic report cover?
- **Decision.** The active semester (template parameter `ActiveSemester`, `2026-FALL`), cumulative: all data so far, not only the last five minutes. If nothing was processed, the report is still generated with zero counts.
- **Reason.** A summary of course registrations and occupancy is a state, not an event stream. A report that is always produced is easier to monitor.
- **Implementation.** `build_report` queries the two global secondary indexes by semester.
- **Limitation.** One semester per report; a new semester needs a new parameter value or a second schedule.

### D9. Workflow type

- **Scenario.** Standard or Express workflows?
- **Decision.** Standard for both.
- **Reason.** State-changing steps run exactly once, the full execution history is visible (needed for the demo and for debugging), and the cost at this volume is negligible. See section 8.1 for the trade-off.
- **Implementation.** `Type: STANDARD` in the template.
- **Limitation.** Higher cost per transition than Express at very high volume.

### D10. Database

- **Scenario.** Which database?
- **Decision.** Amazon DynamoDB, on-demand.
- **Reason.** See section 4.
- **Implementation.** Eight tables and two indexes in `template.yaml`.
- **Limitation.** No ad-hoc queries or joins; new reports need a new index or an export.

### D11. Notification failure

- **Scenario.** The registration was stored, but sending the notification fails.
- **Decision.** The registration result stays as it is (no re-processing, no rollback). `notificationStatus = FAILED` is stored and the execution ends successfully in a distinct terminal state.
- **Reason.** The student is enrolled; losing a message must not undo that. A separate status lets an operator find and resend failed notifications.
- **Implementation.** Catch on `SendNotification` → `MarkNotificationFailed` (direct DynamoDB `UpdateItem`) → Succeed `CompletedNotificationFailed`. Test T14.
- **Limitation.** There is no automatic resend.

### D12. Business outcome versus technical outcome

- **Scenario.** When is an execution "failed"?
- **Decision.** A business rejection ends in a **Succeed** state (processing worked, the registration was rejected). A technical failure ends in a **Fail** state after the failure was recorded.
- **Reason.** A failed execution in the console should always mean "something is broken", never "the student owes tuition".
- **Implementation.** Rejections go to `RequestRejected` or `RegistrationCompleted`; `RecordFailure` leads to `RegistrationFailed`.
- **Limitation.** Operators must read the registration record to see why a request was rejected.

### D13. Tooling

- **Scenario.** How are data seeded and tests run?
- **Decision.** The seed tool is a Rust program (`tools/seed`) that reuses the models of `crates/common`; the test runner is a bash script (`scripts/run-test.sh`) based on the AWS CLI.
- **Reason.** One language for the code base; a shell script is the simplest way to upload a file and wait for a result.
- **Implementation.** `cargo run -p seed -- --reset` empties every table and reloads the fictional data. `scripts/run-test.sh <Txx>` uploads the inputs of a test, waits for the execution and prints the stored record with before/after counters.
- **Limitation.** The scripts need the AWS CLI and `jq`.

### D14. Malformed or invalid files

- **Scenario.** The uploaded file is not JSON, has no usable `registrationId`, or fails the structural checks (missing field, bad id characters, no courses, more than 8 courses, wrong semester).
- **Decision.** The request is rejected and recorded. Without a usable `registrationId` it is stored under `INVALID#<s3 object key>`. The execution ends in `RequestRejected` (Succeed).
- **Reason.** A bad file is a business problem, not a system failure, and it must leave a trace.
- **Implementation.** `load_request` returns a `ValidationError`; the Catch routes to `RecordMalformedRequest` or `RecordInvalidRequest`. Test T2.
- **Limitation.** These records are not part of the semester report, because they have no semester.

### D15. Fault injection for the failure tests

- **Scenario.** T9 and T10 need a temporary and a permanent failure on demand, and the demo must show them.
- **Decision.** The request may contain `simulateFailure` (`step`, `type` = `TRANSIENT` / `PERMANENT`, `times`). It is active only while the template parameter `FaultInjectionEnabled` is `true`. There is no hidden randomness.
- **Reason.** Failure handling must be demonstrable and repeatable.
- **Implementation.** The Lambda of the named step increments a counter in the `FaultInjection` table and throws `TransientError` while the counter is at most `times`, or `PermanentError` every time.
- **Limitation.** It is a test mechanism, not a business feature. In a real deployment `FaultInjectionEnabled` must be `false`.

### D16. Registration eligibility and tuition

- **Scenario.** What makes a student allowed to register?
- **Decision.** The student must exist, have status `ACTIVE` and have `eligible = true`, and the tuition status must be `PAID`. Otherwise the whole request is rejected with `STUDENT_NOT_FOUND`, `STUDENT_NOT_ELIGIBLE` or `TUITION_OUTSTANDING`.
- **Reason.** These conditions belong to the student, not to a single course, so no course of the request can be accepted. A separate `eligible` flag lets the university block an active student for any other reason.
- **Implementation.** `check_eligibility` and `check_tuition` run in the `StudentChecks` Parallel state; the `IsStudentEligible` Choice state routes to the rejection. If both fail, the eligibility reason is reported. Tests T2 and T3.
- **Limitation.** Tuition is a single status: no partial payments, amount thresholds or deadlines.

## 6. Deployment and configuration

### Prerequisites

Rust (stable), `cargo-lambda` (with `zig`), AWS CLI v2, AWS SAM CLI and `jq`. An AWS account with credentials for a named profile in `~/.aws` (never in the repository).

### Configuration

| Template parameter | Default | Meaning |
|---|---|---|
| `ActiveSemester` | `2026-FALL` | The semester that requests must name and that the report covers |
| `ReportScheduleState` | `ENABLED` | `ENABLED` or `DISABLED`; use `DISABLED` outside tests and demos to avoid needless executions |
| `FaultInjectionEnabled` | `true` | Allows `simulateFailure` in requests (T9, T10, T14). Set `false` for any real use |

`samconfig.toml` holds only the stack name (`course-registration`), the region (`eu-central-1`) and the capability `CAPABILITY_IAM`. It contains no account id and no profile.

### Steps

```bash
export AWS_PROFILE=<your-profile>

sam build
sam deploy                                   # add --parameter-overrides to change parameters
# example: deploy with the schedule switched off
sam deploy --parameter-overrides ReportScheduleState=DISABLED

cargo run -p seed -- --reset                 # load the fictional data

# run a test (inputs in tests/<Txx>/)
scripts/run-test.sh T1

# wait for a scheduled report (needs ReportScheduleState=ENABLED)
scripts/check-report.sh
```

Note: parameters that are not named in `--parameter-overrides` fall back to the template default, so repeat `ReportScheduleState=DISABLED` on every deploy if the schedule must stay off.

To try the system by hand, upload any file to the bucket under `incoming/`, for example `samples/REG-1001.json`:

```bash
aws s3 cp samples/REG-1001.json s3://<DATA_BUCKET_NAME>/incoming/REG-1001.json
```

The bucket name is the stack output `DataBucketName`. An execution of the registration workflow starts within a second; the result is stored in the `Registrations` table. A file under `reports/` starts nothing.

### Clean-up

```bash
sam delete --stack-name course-registration
```

Empty the bucket first if it still contains objects.

## 7. Tests

Scenarios T1–T14 are in `tests/<Txx>/` (input files and `expected.md`). The results of the evidence run on the deployed stack, with input, expected result, actual result and the Step Functions execution name of every scenario, are in [`tests/RESULTS.md`](tests/RESULTS.md).

| Test | Scenario |
|---|---|
| T1 | Valid request (the assignment's example) |
| T2 | Inactive student, unknown student, request without courses, file that is not JSON |
| T3 | Outstanding tuition |
| T4 | Unmet prerequisite |
| T5 | Full section |
| T6 | Six courses with mixed outcomes |
| T7 | Timetable conflict |
| T8 | Credit limit exceeded |
| T9 | Temporary failure and retry |
| T10 | Permanent failure and catch |
| T11 | Duplicate request and already enrolled course |
| T12 | Successful registration with before/after database values |
| T13 | Scheduled report |
| T14 | Notification failure |

The pure business rules (validation, conflicts, credit limit, cancellation mapping, report maths) also have unit tests: `cargo test`.

## 8. Architecture and scalability questions

### 8.1 Standard or Express workflows?

Both workflows are **Standard**. Standard gives exactly-once execution of every state and keeps the complete history of an execution for up to a year, so every approval, rejection and retry can be inspected. A registration changes data (seats, credits), so a state must never run twice by accident; Standard guarantees that at the workflow level.

Express workflows are cheaper per request and handle a much higher start rate, but they run at-least-once, last at most five minutes and keep no console history. They would fit a very high-volume front part of the pipeline. This system would also tolerate at-least-once execution, because the state-changing step is idempotent (conditional writes and the duplicate gate), so a move to Express is possible if cost becomes the problem. For this assignment the visibility of Standard (demo, debugging, audit) and its exactly-once semantics are worth more than the saving. A registration takes seconds, well below the Standard limits.

### 8.2 DynamoDB under concurrent Lambda executions

The reasons for choosing DynamoDB are in section 4 (decision D10). Under load, many Lambda instances read and write the same tables at the same time. The design relies on DynamoDB's conditional writes and transactions, not on locks in the code:

- every state change that must not happen twice is a conditional write (`attribute_not_exists` for the claim and for the enrolment);
- the two counters change only in one `TransactWriteItems` call, which is atomic and isolated;
- reads that only filter early (`check_course`) are allowed to be stale, because the transaction repeats the decisive condition.

Two cases need care. A very popular section is a **hot item**: all requests update the same `Sections` item, which DynamoDB limits per partition (about 1,000 write units per second per item), and a transaction costs double. If two transactions touch the same item at the same moment, one is cancelled with a conflict; `enroll_course` maps that to `TransientError` and Step Functions retries it with backoff and jitter. Throttling is handled the same way. On-demand capacity absorbs the table-level peak, but it needs a short time to adapt to a sudden jump in traffic.

### 8.3 Which steps run in parallel and which run sequentially, and why

- **Parallel: the three student checks** (eligibility, tuition, context). They read different data and do not depend on each other, so the Parallel state costs the time of the slowest branch instead of the sum. The price: all three run even if the student turns out to be ineligible, which is a few cheap reads.
- **Parallel: the per-course checks** (Map, `MaxConcurrency` 10). A request may contain up to 8 courses; each check reads only that course and section.
- **Sequential: conflict resolution.** It needs all course results together and applies the priority rule in request order.
- **Sequential: enrolment** (Map, `MaxConcurrency` 1). Every transaction updates the same `StudentSemesters` item, so running them in parallel would only cause transaction conflicts and retries, and it would break the request-order priority.
- **Sequential: finalize, then notify.** The notification must report the stored result.

### 8.4 50,000 registration requests in 10 minutes

That is about 83 requests per second on average, with a higher peak at the start. Estimated bottlenecks of this implementation:

1. **Step Functions.** Each execution makes roughly 25–30 state transitions, so 50,000 requests are about 1.5 million transitions. Standard workflows are billed per transition (tens of dollars for this run) and have account quotas for the start rate and for state transitions per second that are close to this load. Quotas must be checked and raised in advance.
2. **Lambda concurrency.** The account limit on concurrent executions (1,000 by default, and lower on new accounts) is shared by all 11 functions. At peak, one request keeps several functions busy. Reserved concurrency for the critical functions and a limit request protect against throttling.
3. **DynamoDB.** Table-level capacity is fine with on-demand, but the hot `Sections` items are not (section 8.2): thousands of students asking for the same few popular sections serialise on those items.
4. **S3 → EventBridge → Step Functions start.** The start call has its own rate limit; a burst above it loses nothing in EventBridge (which retries) but delays the start.

**Buffering with a queue.** To absorb a spike, put Amazon SQS between the trigger and the workflow: the S3 event goes through EventBridge into an SQS queue, and a consumer (EventBridge Pipes, or a Lambda with a limited batch size and reserved concurrency) starts the executions at a rate the downstream limits allow. The queue gives a smooth load, retries, and a dead-letter queue for requests that keep failing. The duplicate gate already makes it safe if SQS delivers a message twice. A further option is to use Express workflows for the cheap validation steps and call a Standard workflow only for the state-changing part.

### 8.5 Two students competing for the last seat, and one student exceeding the credit limit with two requests

Both cases are decided by the single transaction in `enroll_course`. For one course it runs `TransactWriteItems` with three items:

1. `Put Enrollments` with the condition `attribute_not_exists(studentId)` — otherwise `ALREADY_ENROLLED`;
2. `Update Sections SET enrolledCount = enrolledCount + 1` with the condition `enrolledCount < maxCapacity` — otherwise `CAPACITY_FULL`;
3. `Update StudentSemesters SET registeredCredits = registeredCredits + credits` with the condition that the new total stays within `maxCredits` — otherwise `CREDIT_LIMIT_EXCEEDED`.

Either all three succeed or none is applied.

- **Last seat.** If two students try at the same moment, DynamoDB serialises the two updates of the section item. The first sees `enrolledCount < maxCapacity` and wins; for the second the condition is false and its whole transaction is cancelled, so it gets `CAPACITY_FULL` and its own enrolment and credits are not written. The early capacity check in `check_course` is only a filter; the transaction decides. The count can never exceed the capacity.
- **Two requests from one student.** Both requests update the same `StudentSemesters` item. The condition is evaluated against the stored total, so the second request is rejected for exactly the courses that no longer fit, even if both requests passed their early checks with the same old total.
- **Safe retries.** If a Lambda is retried after the transaction already succeeded, the existing enrolment carries the same `registrationId`; the function treats that as "already done" and reports success instead of enrolling twice.

## 9. Known limitations

- **Partial results after a technical failure.** Courses are enrolled one by one. If a technical failure happens after some courses were enrolled, those enrolments stay and the registration is recorded as `FAILED`; there is no compensation step.
- **Concurrent requests of one student can create a timetable conflict.** Conflicts are checked against the enrolments read at the start of the workflow, and the enrolment transaction has no timetable condition. If one student sends two requests with overlapping courses at the same moment, both can be approved. Capacity, credit limit and duplicate courses stay protected, because the transaction checks them. A fix would be a per-student version number checked inside the transaction, or processing the requests of one student one at a time (for example with an SQS FIFO queue).
- **Failed ids cannot be reused.** A `FAILED` request that is uploaded again with the same `registrationId` is treated as a duplicate.
- **Malformed files** are stored as `INVALID#<s3 key>` and are not part of the semester report.
- **Report scope.** One semester per report and cumulative; the report is computed from `Query` calls on the two indexes, so a very large semester needs pagination time and a longer Lambda timeout.
- **Validation errors from DynamoDB are treated as transient.** A `ValidationException` of the database (a bug, not a temporary condition) is mapped to `TransientError` and is retried three times before it ends in the catch path.
- **Idempotency relies on conditional writes** and the `registrationId` check, not on a client request token.
- **No automatic notification resend,** and the notification is only simulated (logged).
- **Counters are redundant data** (D7) and must be kept consistent if data is edited by hand.
- **Hot sections** limit the throughput of one popular section (section 8.2).
- **Fault injection** is enabled by default in the template (`FaultInjectionEnabled=true`) so that the failure tests run; turn it off for real use.
- **Authentication and authorisation of the uploader are out of scope.** Anyone who may write to `incoming/` may submit a request.
- **No real e-mail or SMS** and no integration with a real student information system; all data is fictional.

## 10. Repository layout

```
.
├── README.md                 this file
├── LICENSE                   MIT license
├── template.yaml             SAM template: tables, bucket, Lambdas, IAM, EventBridge rule, Scheduler
├── samconfig.toml            stack name, region, capabilities (no account data)
├── Cargo.toml                Rust workspace
├── crates/common/            shared models, DynamoDB access, business rules, error type
├── lambdas/<function>/       one binary crate per Lambda function
├── statemachine/             registration.asl.json, report.asl.json
├── infra/                    standalone copies of the EventBridge rule and Scheduler configuration
├── db/                       data model (schema.md) and fictional seed data
├── tools/seed/               Rust seed and reset tool
├── scripts/                  run-test.sh, check-report.sh
├── samples/                  sample registration files and Lambda test events
├── tests/                    T1–T14 inputs, expected results and RESULTS.md
└── architecture/             architecture diagram (.drawio and .png)
```

## 11. License

Released under the [MIT License](LICENSE). Copyright (c) 2026 Çağan Koyunseven.
