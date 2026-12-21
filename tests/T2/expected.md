# T2: invalid or ineligible student

1. `STU-102` is `INACTIVE`: `REJECTED`, `STUDENT_NOT_ELIGIBLE`.
2. `STU-999` does not exist: `REJECTED`, `STUDENT_NOT_FOUND`.
3. Structurally invalid request (no courses): `REJECTED`, `INVALID_REQUEST: courses`, stored as `INVALID#<s3 key>`.
4. File that is not JSON: `REJECTED`, `INVALID_REQUEST` (ValidationError caught), stored as `INVALID#<s3 key>`.

All executions end `SUCCEEDED` (business rejection, decision D12).
