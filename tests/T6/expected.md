# T6: multiple courses, mixed outcomes

`STU-106` requests six courses; each gets its own result:

- `SE4458-01` approved
- `SE3355-02` rejected `ALREADY_COMPLETED` (passed before)
- `SE3310-01` approved
- `MATH2101-01` rejected `TIMETABLE_CONFLICT` (overlaps `SE3310-01`; the earlier course wins)
- `ENG1101-01` rejected `ALREADY_COMPLETED`
- `SE9999-01` rejected `COURSE_NOT_FOUND`

Status `PARTIALLY_APPROVED`.
