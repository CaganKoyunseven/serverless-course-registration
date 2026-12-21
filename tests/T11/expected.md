# T11: duplicate registration request

1. First upload: `APPROVED`, two enrolments.
2. Same `registrationId` uploaded again: execution ends in `DuplicateIgnored`, the stored record is unchanged, `duplicateAttempts = 1`, counters unchanged.
3. New `registrationId` for a course already enrolled: `SE4458-01` rejected `ALREADY_ENROLLED`, counters unchanged.
