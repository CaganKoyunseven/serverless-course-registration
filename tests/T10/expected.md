# T10: permanent service failure

`simulateFailure`: `CHECK_TUITION`, `PERMANENT`.

Expected: `PermanentError` is not retried; the Parallel state's Catch routes to `FailedAtStudentChecks`, then `RecordFailure` stores status `FAILED`, `failedStep = StudentChecks` and the error; the execution ends in the Fail state `RegistrationFailed`. No enrolment, no capacity change.
