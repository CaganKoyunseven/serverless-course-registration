# T14: notification failure (extra scenario, assignment section 4)

`simulateFailure`: `NOTIFY`, `PERMANENT`.

Expected: both courses are enrolled and the registration stays `APPROVED`. The notification step fails with `PermanentError`; its Catch routes to `MarkNotificationFailed`, which stores `notificationStatus = FAILED`. The execution ends in the Succeed state `CompletedNotificationFailed`. The completed registration is not repeated or rolled back (decision D11).
