# T13: scheduled workflow execution

No upload is needed. EventBridge Scheduler starts the reporting workflow every five minutes with the input `{"semester": "2026-FALL"}`.

Expected:

- A new object `reports/2026-FALL/report-<timestamp>.json` appears automatically every five minutes, and `reports/2026-FALL/latest.json` is overwritten with the newest report.
- The report contains `semester`, `generatedAt`, `totals` (`processed`, `approved`, `partiallyApproved`, `rejected`, `failed`, `processing`, `duplicateAttempts`), `sections[]` (`enrolled`, `capacity`, `remaining`, `occupancyPercent`) and `fullSections[]`.
- With no processed requests the report is still created with all totals 0.
- Writing to `reports/` does not start the registration workflow (the EventBridge rule only matches `incoming/*.json`).

`scripts/check-report.sh` waits for the next scheduled report and prints it.
