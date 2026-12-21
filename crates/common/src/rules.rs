//! Pure business rules for the student checks. No I/O, so they are easy to test.

use crate::models::{Course, EnrolledCourse, HistoryEntry, Section, Student};

pub const STUDENT_NOT_FOUND: &str = "STUDENT_NOT_FOUND";
pub const STUDENT_NOT_ELIGIBLE: &str = "STUDENT_NOT_ELIGIBLE";
pub const TUITION_OUTSTANDING: &str = "TUITION_OUTSTANDING";

pub const COURSE_NOT_FOUND: &str = "COURSE_NOT_FOUND";
pub const SECTION_NOT_FOUND: &str = "SECTION_NOT_FOUND";
pub const ALREADY_COMPLETED: &str = "ALREADY_COMPLETED";
pub const ALREADY_ENROLLED: &str = "ALREADY_ENROLLED";
pub const PREREQUISITE_NOT_MET: &str = "PREREQUISITE_NOT_MET";
pub const CAPACITY_FULL: &str = "CAPACITY_FULL";
pub const DUPLICATE_COURSE_IN_REQUEST: &str = "DUPLICATE_COURSE_IN_REQUEST";
pub const TIMETABLE_CONFLICT: &str = "TIMETABLE_CONFLICT";
pub const CREDIT_LIMIT_EXCEEDED: &str = "CREDIT_LIMIT_EXCEEDED";

/// The student must exist, be `ACTIVE` and be flagged eligible.
pub fn eligibility(student: Option<&Student>) -> Result<(), &'static str> {
    let student = student.ok_or(STUDENT_NOT_FOUND)?;
    if student.status == "ACTIVE" && student.eligible {
        Ok(())
    } else {
        Err(STUDENT_NOT_ELIGIBLE)
    }
}

/// Tuition must be fully paid.
pub fn tuition(student: Option<&Student>) -> Result<(), &'static str> {
    let student = student.ok_or(STUDENT_NOT_FOUND)?;
    if student.tuition_status == "PAID" {
        Ok(())
    } else {
        Err(TUITION_OUTSTANDING)
    }
}

/// Per-course checks done before enrolment, in this order (the first failure wins):
/// course exists, section exists, not already passed (D5), not already enrolled
/// this semester (D3b), every prerequisite passed (D4), and a free seat.
///
/// The seat check is only a pre-check; the real guarantee is the conditional
/// write in `enroll_course`.
pub fn course(
    course: Option<&Course>,
    section: Option<&Section>,
    history: &[HistoryEntry],
    enrollments: &[EnrolledCourse],
) -> Result<(), &'static str> {
    let course = course.ok_or(COURSE_NOT_FOUND)?;
    let section = section.ok_or(SECTION_NOT_FOUND)?;

    let passed = |id: &str| {
        history
            .iter()
            .any(|h| h.course_id == id && h.status == "PASSED")
    };

    if passed(&course.course_id) {
        return Err(ALREADY_COMPLETED);
    }
    if enrollments.iter().any(|e| e.course_id == course.course_id) {
        return Err(ALREADY_ENROLLED);
    }
    if !course.prerequisites.iter().all(|p| passed(p)) {
        return Err(PREREQUISITE_NOT_MET);
    }
    if section.enrolled_count >= section.max_capacity {
        return Err(CAPACITY_FULL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn student(status: &str, eligible: bool, tuition_status: &str) -> Student {
        Student {
            student_id: "S1".into(),
            name: "Test Student".into(),
            status: status.into(),
            eligible,
            tuition_status: tuition_status.into(),
            max_credits: 18,
        }
    }

    #[test]
    fn active_eligible_student_passes() {
        assert_eq!(eligibility(Some(&student("ACTIVE", true, "PAID"))), Ok(()));
    }

    #[test]
    fn unknown_student_is_not_found() {
        assert_eq!(eligibility(None), Err(STUDENT_NOT_FOUND));
        assert_eq!(tuition(None), Err(STUDENT_NOT_FOUND));
    }

    #[test]
    fn inactive_or_flagged_student_is_not_eligible() {
        let inactive = student("INACTIVE", false, "PAID");
        assert_eq!(eligibility(Some(&inactive)), Err(STUDENT_NOT_ELIGIBLE));
        let suspended = student("SUSPENDED", true, "PAID");
        assert_eq!(eligibility(Some(&suspended)), Err(STUDENT_NOT_ELIGIBLE));
        let flagged = student("ACTIVE", false, "PAID");
        assert_eq!(eligibility(Some(&flagged)), Err(STUDENT_NOT_ELIGIBLE));
    }

    #[test]
    fn outstanding_tuition_is_rejected() {
        let owing = student("ACTIVE", true, "OUTSTANDING");
        assert_eq!(tuition(Some(&owing)), Err(TUITION_OUTSTANDING));
        assert_eq!(tuition(Some(&student("ACTIVE", true, "PAID"))), Ok(()));
    }

    fn course_row(id: &str, prerequisites: &[&str]) -> Course {
        Course {
            course_id: id.into(),
            name: "Test Course".into(),
            credits: 3,
            prerequisites: prerequisites.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn section_row(enrolled: u32, capacity: u32) -> Section {
        Section {
            course_id: "SE4458".into(),
            section_id: "01".into(),
            semester: "2026-FALL".into(),
            max_capacity: capacity,
            enrolled_count: enrolled,
            schedule: vec![],
        }
    }

    fn history(course_id: &str, status: &str) -> HistoryEntry {
        HistoryEntry {
            course_id: course_id.into(),
            status: status.into(),
        }
    }

    fn enrolled(course_id: &str) -> EnrolledCourse {
        EnrolledCourse {
            course_id: course_id.into(),
            section_id: "01".into(),
            credits: 3,
            schedule: vec![],
        }
    }

    #[test]
    fn missing_course_or_section() {
        let c = course_row("SE4458", &[]);
        assert_eq!(course(None, None, &[], &[]), Err(COURSE_NOT_FOUND));
        assert_eq!(course(Some(&c), None, &[], &[]), Err(SECTION_NOT_FOUND));
    }

    #[test]
    fn free_course_without_prerequisites_passes() {
        let c = course_row("SE4458", &[]);
        assert_eq!(
            course(Some(&c), Some(&section_row(0, 40)), &[], &[]),
            Ok(())
        );
    }

    #[test]
    fn prerequisite_must_be_passed() {
        let c = course_row("SE4458", &["SE3355"]);
        let s = section_row(0, 40);
        assert_eq!(
            course(Some(&c), Some(&s), &[], &[]),
            Err(PREREQUISITE_NOT_MET)
        );
        // FAILED and IN_PROGRESS do not count (D4).
        for status in ["FAILED", "IN_PROGRESS"] {
            let h = [history("SE3355", status)];
            assert_eq!(
                course(Some(&c), Some(&s), &h, &[]),
                Err(PREREQUISITE_NOT_MET)
            );
        }
        let h = [history("SE3355", "PASSED")];
        assert_eq!(course(Some(&c), Some(&s), &h, &[]), Ok(()));
    }

    #[test]
    fn passed_course_cannot_be_retaken_but_failed_can() {
        let c = course_row("SE4458", &[]);
        let s = section_row(0, 40);
        let passed = [history("SE4458", "PASSED")];
        assert_eq!(
            course(Some(&c), Some(&s), &passed, &[]),
            Err(ALREADY_COMPLETED)
        );
        let failed = [history("SE4458", "FAILED")];
        assert_eq!(course(Some(&c), Some(&s), &failed, &[]), Ok(()));
    }

    #[test]
    fn already_enrolled_this_semester() {
        let c = course_row("SE4458", &[]);
        let s = section_row(0, 40);
        assert_eq!(
            course(Some(&c), Some(&s), &[], &[enrolled("SE4458")]),
            Err(ALREADY_ENROLLED)
        );
    }

    #[test]
    fn full_section_is_rejected_but_last_seat_is_free() {
        let c = course_row("SE4458", &[]);
        assert_eq!(
            course(Some(&c), Some(&section_row(2, 2)), &[], &[]),
            Err(CAPACITY_FULL)
        );
        assert_eq!(course(Some(&c), Some(&section_row(1, 2)), &[], &[]), Ok(()));
    }
}
