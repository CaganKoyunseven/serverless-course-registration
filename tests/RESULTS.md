# Test results

Evidence run on the deployed stack `course-registration` (eu-central-1), 2026-12-22, starting from the seed state (`cargo run -p seed -- --reset`). Every test was started with `scripts/run-test.sh <Txx>`; T13 with `scripts/check-report.sh`.

- Inputs are in `tests/<Txx>/`, the expectation in `tests/<Txx>/expected.md`. `{{RUN}}` in an input is replaced by a unique number so a test can be repeated.
- Each test uses its own fictional student, so the tests do not depend on each other. The section counters (`enrolledCount`) are cumulative across tests, so the "before" values below grow as the run progresses.
- "Execution" is the Step Functions execution name (open it in the console under the registration state machine).
- Result: **all 14 scenarios passed** (T1–T14).

| Test | Scenario | Result |
|---|---|---|
| T1 | Valid request | PASS |
| T2 | Inactive, unknown and malformed requests | PASS |
| T3 | Outstanding tuition | PASS |
| T4 | Unmet prerequisite | PASS |
| T5 | Full section | PASS |
| T6 | Six courses, mixed outcomes | PASS |
| T7 | Timetable conflict | PASS |
| T8 | Credit limit | PASS |
| T9 | Transient failure and retry | PASS |
| T10 | Permanent failure and catch | PASS |
| T11 | Duplicate request | PASS |
| T12 | Successful registration, database effects | PASS |
| T13 | Scheduled report | PASS |
| T14 | Notification failure | PASS |

Counter notation: `SE4458-01=0 → 1` means `enrolledCount` of that section before → after; `credits` is `registeredCredits` of the student for the semester.

---

## T1 — valid request

- Input: `tests/T1/1-valid.json` (`STU-101`, `SE4458-01`, `SE3355-02`, `SE4402-01`)
- Expected: `APPROVED`, three approved items, `notificationStatus = SENT`, execution `SUCCEEDED`.
- Actual: `APPROVED`, all three items `APPROVED`, `notificationStatus = SENT`. Counters `SE4458-01=0 → 1`, `SE3355-02=0 → 1`, `SE4402-01=0 → 1`, `credits=0 → 9`.
- Execution: `4ed2158f-d2cd-bdff-8c75-427391b40c08_986ac17c-b224-3856-94a2-c8c24d31f85a` → `SUCCEEDED`

## T2 — invalid or ineligible student

All four executions end `SUCCEEDED` (a business rejection is not a technical failure, decision D12). No counter changed.

| Input | Expected | Actual | Execution |
|---|---|---|---|
| `1-inactive.json` (`STU-102`) | `REJECTED`, `STUDENT_NOT_ELIGIBLE` | `REJECTED`, `STUDENT_NOT_ELIGIBLE` | `5b1a7726-155a-2f26-8af0-9e951d5e76ed_f68bb017-72d9-0007-057b-8d10cd897beb` |
| `2-unknown.json` (`STU-999`) | `REJECTED`, `STUDENT_NOT_FOUND` | `REJECTED`, `STUDENT_NOT_FOUND` | `b9cea24c-5a63-bb70-7931-ab446ca386f6_f92cfd88-0424-d99e-4886-8f5335be824d` |
| `3-invalid-no-courses.json` | `REJECTED`, `INVALID_REQUEST: courses`, stored as `INVALID#<key>` | `REJECTED`, `INVALID_REQUEST: courses` | `4bccc941-2ff8-0d32-73d6-c5386a17f6f1_6e5f4935-ffc7-cee5-2785-4c53833e1002` |
| `4-invalid-malformed.json` (not JSON) | `REJECTED`, `INVALID_REQUEST`, stored as `INVALID#<key>` | `REJECTED`, `INVALID_REQUEST` | `31f9a803-3866-f150-810d-ef7fb17fde60_efa5f589-7a51-1d36-38e9-96000c176155` |

## T3 — outstanding tuition

- Input: `tests/T3/1-tuition.json` (`STU-103`, `SE4458-01`, `SE3310-01`)
- Expected: `REJECTED`, `TUITION_OUTSTANDING`, every course rejected, no capacity change.
- Actual: `REJECTED`, `TUITION_OUTSTANDING`, both items `REJECTED TUITION_OUTSTANDING`. Counters `SE4458-01=1 → 1`, `SE3310-01=0 → 0`, `credits=0 → 0`.
- Execution: `48fcd573-47d6-5588-84bb-e2594986e027_128fc117-6520-fe70-0983-61a06e871e03` → `SUCCEEDED`

## T4 — prerequisite not satisfied

- Input: `tests/T4/1-prerequisite.json` (`STU-104`, `SE4458-01`, `SE3310-01`)
- Expected: `SE4458-01` rejected `PREREQUISITE_NOT_MET`, `SE3310-01` approved, `PARTIALLY_APPROVED`.
- Actual: `PARTIALLY_APPROVED`; `SE4458-01 REJECTED PREREQUISITE_NOT_MET`, `SE3310-01 APPROVED`. Counters `SE4458-01=1 → 1`, `SE3310-01=0 → 1`, `credits=0 → 3`.
- Execution: `197036c1-9dff-f5fa-e2f8-3e3ea9792367_541bb1c3-24d3-b615-0264-1b9c8dfa7570` → `SUCCEEDED`

## T5 — section without capacity

- Input: `tests/T5/1-full-section.json` (`STU-105`, `SE4402-02`, `SE3355-01`)
- Expected: `SE4402-02` rejected `CAPACITY_FULL` with `enrolledCount` unchanged at 2, `SE3355-01` approved, `PARTIALLY_APPROVED`.
- Actual: `PARTIALLY_APPROVED`; `SE4402-02 REJECTED CAPACITY_FULL`, `SE3355-01 APPROVED`. Counters `SE4402-02=2 → 2`, `SE3355-01=0 → 1`, `credits=0 → 3`.
- Execution: `ebd5bfd6-9e04-f0e6-1246-858d8d50a2b7_02dd16c7-281e-7909-8f88-65c2e04a815f` → `SUCCEEDED`

## T6 — multiple courses, mixed outcomes

- Input: `tests/T6/1-mixed.json` (`STU-106`, six courses)
- Expected: every course has its own result (two approved, three rejected for different reasons, one unknown course), `PARTIALLY_APPROVED`.
- Actual: `PARTIALLY_APPROVED`

  | Course | Result |
  |---|---|
  | `SE4458-01` | `APPROVED` |
  | `SE3355-02` | `REJECTED ALREADY_COMPLETED` |
  | `SE3310-01` | `APPROVED` |
  | `MATH2101-01` | `REJECTED TIMETABLE_CONFLICT` |
  | `ENG1101-01` | `REJECTED ALREADY_COMPLETED` |
  | `SE9999-01` | `REJECTED COURSE_NOT_FOUND` |

  Counters `SE4458-01=1 → 2`, `SE3310-01=1 → 2`; the four rejected courses unchanged; `credits=0 → 6`.
- Execution: `7cbf5c90-5258-6874-0de8-64a248939534_b7ffe72c-ec0f-fa7d-73d6-71f106ba907f` → `SUCCEEDED`

## T7 — timetable conflict

- Input: `tests/T7/1-conflict.json` (`STU-107`, `SE3310-01` MON 09:00–11:50, `MATH2101-01` MON 10:00–12:50)
- Expected: `SE3310-01` approved, `MATH2101-01` rejected `TIMETABLE_CONFLICT`, `PARTIALLY_APPROVED`.
- Actual: `PARTIALLY_APPROVED`; `SE3310-01 APPROVED`, `MATH2101-01 REJECTED TIMETABLE_CONFLICT`. Counters `SE3310-01=2 → 3`, `MATH2101-01=0 → 0`, `credits=0 → 3`.
- Execution: `abc22376-eed2-0769-0381-6dcbb1b93f26_e6eea77a-a047-72a0-570a-4d577907225e` → `SUCCEEDED`

## T8 — credit limit exceeded

- Input: `tests/T8/1-credit-limit.json` (`STU-108`, `maxCredits` 9, three 3-credit courses and `ENG1101-01`)
- Expected: first three approved, `ENG1101-01` rejected `CREDIT_LIMIT_EXCEEDED`, `registeredCredits = 9`, `PARTIALLY_APPROVED`.
- Actual: `PARTIALLY_APPROVED`; `SE3310-01`, `SE3355-01`, `SE4402-01` `APPROVED`, `ENG1101-01 REJECTED CREDIT_LIMIT_EXCEEDED`. Counters `SE3310-01=3 → 4`, `SE3355-01=1 → 2`, `SE4402-01=1 → 2`, `ENG1101-01=0 → 0`, `credits=0 → 9`.
- Execution: `ac3306b2-3e79-e80d-a9b0-3081b0b9a382_55ccdfd1-35d2-69db-107f-efe206a14d5e` → `SUCCEEDED`

## T9 — temporary service failure (Retry)

- Input: `tests/T9/1-transient.json` (`STU-109`, `simulateFailure`: `CHECK_TUITION`, `TRANSIENT`, `times: 2`)
- Expected: the CheckTuition task fails twice with `TransientError`, the Retry policy runs it again, the third attempt succeeds. `APPROVED`, execution `SUCCEEDED`.
- Actual: `APPROVED`, both items `APPROVED`, `notificationStatus = SENT`. Counters `SE4458-01=2 → 3`, `SE3310-01=4 → 5`, `credits=0 → 6`. The two failed attempts and the retries are visible in the execution history.
- Execution: `eb198da4-156d-9125-5e62-1094b6828536_d985894d-0bfa-e289-69af-b6a068b904e5` → `SUCCEEDED`

## T10 — permanent service failure (Catch)

- Input: `tests/T10/1-permanent.json` (`STU-110`, `simulateFailure`: `CHECK_TUITION`, `PERMANENT`)
- Expected: `PermanentError` is not retried; Catch routes through `RecordFailure`; status `FAILED`, `failedStep = StudentChecks`; execution ends in the Fail state `RegistrationFailed`; no capacity change.
- Actual: status `FAILED`, `failedStep = StudentChecks`, no items. Counters `SE4458-01=3 → 3`, `SE3310-01=5 → 5`, `credits=0 → 0`.
- Execution: `dd7b9866-3ed3-aa57-94c6-c667f3446250_2152fd74-08da-a7be-407e-6dc7d64a4bb4` → `FAILED` (the intended terminal state)

## T11 — duplicate registration request

| Step | Input | Expected | Actual | Execution |
|---|---|---|---|---|
| 1 | `1-first.json` | `APPROVED`, two enrolments | `APPROVED`; counters `SE4458-01=3 → 4`, `SE3310-01=5 → 6`, `credits=0 → 6` | `5e0ac3ac-6de2-c391-5ee8-578f59fb47e9_477b569d-9478-1df5-1a69-d37d975e09c9` → `SUCCEEDED` |
| 2 | `2-same-file-again.json` (same `registrationId`) | `DuplicateIgnored`, record unchanged, `duplicateAttempts = 1`, counters unchanged | record still `APPROVED`, `duplicateAttempts = 1`; counters `4 → 4`, `6 → 6`, `credits=6 → 6` | `e5dbd5d0-9865-5fb4-0b8d-3a1d96dfe784_9d7bd550-74f5-fca4-80eb-d500821ed426` → `SUCCEEDED` |
| 3 | `3-new-request-same-course.json` (new id, course already enrolled) | `SE4458-01` rejected `ALREADY_ENROLLED`, counters unchanged | `REJECTED`, `SE4458-01 REJECTED ALREADY_ENROLLED`; counter `4 → 4`, `credits=6 → 6` | `4316e4a9-b7af-2754-c8de-a171770a0223_3fe96d02-de27-2c31-3f7a-7d3af6ea553d` → `SUCCEEDED` |

## T12 — successful registration, database effects

- Input: `tests/T12/1-success.json` (`STU-112`, `SE3310-01`, `SE3355-01`)
- Expected: `APPROVED`; both `enrolledCount` +1; `registeredCredits` 0 → 6.
- Actual: `APPROVED`, both items `APPROVED`, `notificationStatus = SENT`. Counters `SE3310-01=6 → 7`, `SE3355-01=2 → 3`, `credits=0 → 6`.
- Execution: `6ca2218e-fb9c-b0fb-52bc-59a13ec458eb_28c2220c-1e99-f17e-99b0-bca63ff8b1a4` → `SUCCEEDED`

## T13 — scheduled report

- Input: none. EventBridge Scheduler starts the report workflow every five minutes with `{"semester": "2026-FALL"}`. For this run the schedule was switched to `ENABLED` for a few minutes and then back to `DISABLED` (template parameter `ReportScheduleState`).
- Expected: a new `reports/2026-FALL/report-<timestamp>.json` appears automatically, `latest.json` is overwritten, the report has all required fields.
- Actual: `reports/2026-FALL/report-20261222T090615Z.json` appeared without any manual trigger; `latest.json` carried the same `generatedAt` (`2026-12-22T09:06:15.819Z`). The report contains `semester`, `generatedAt`, `totals`, `sections[]` and `fullSections[]`.
- Totals in the report match the tests above:

  | Field | Value | Explanation |
  |---|---|---|
  | `processed` | 15 | T1, T2 (2 registrations), T3–T10, T11 (2), T12, T14 |
  | `approved` | 5 | T1, T9, T11, T12, T14 |
  | `partiallyApproved` | 5 | T4, T5, T6, T7, T8 |
  | `rejected` | 4 | T2 (2), T3, T11 follow-up |
  | `failed` | 1 | T10 |
  | `duplicateAttempts` | 1 | T11 |

  Occupancy examples: `SE3310-01` 8 of 40 (20.0 %), `SE4402-02` 2 of 2 (100.0 %, listed in `fullSections`). The two malformed T2 files are stored as `INVALID#<key>` and are not part of the semester report (known limitation).
- Execution (report workflow): `626b2a3d-5df0-4862-8d50-eea9df29a5ef` → `SUCCEEDED`
- Writing to `reports/` did not start the registration workflow (the rule matches `incoming/*.json` only).

## T14 — notification failure

- Input: `tests/T14/1-notification-failure.json` (`simulateFailure`: `NOTIFY`, `PERMANENT`)
- Expected: both courses enrolled, registration stays `APPROVED`, `notificationStatus = FAILED`, execution ends in the Succeed state `CompletedNotificationFailed` (decision D11).
- Actual: `APPROVED`, both items `APPROVED`, `notificationStatus = FAILED`. Counters `SE4458-01=4 → 5`, `SE3310-01=7 → 8`, `credits=0 → 6`.
- Execution: `24b3a502-0bb0-a400-ab63-c2a3799c70b1_aa5cefc6-0360-cf3c-1014-06b8947048a2` → `SUCCEEDED`
