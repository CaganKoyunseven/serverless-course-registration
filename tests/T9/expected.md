# T9: temporary service failure

`simulateFailure`: `CHECK_TUITION`, `TRANSIENT`, `times: 2`.

Expected: the CheckTuition task fails twice with `TransientError`, the Retry policy (2 s, 4 s backoff) runs it again and the third attempt succeeds. Execution `SUCCEEDED`, status `APPROVED`. The retries are visible in the execution history.
