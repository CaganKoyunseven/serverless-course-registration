# T8: credit limit exceeded

`STU-108` has `maxCredits` 9. Three 3-credit courses fill the limit; `ENG1101-01` (2 credits) would make 11.

Expected: first three approved, `ENG1101-01` rejected `CREDIT_LIMIT_EXCEEDED`, `registeredCredits` = 9, status `PARTIALLY_APPROVED`.
