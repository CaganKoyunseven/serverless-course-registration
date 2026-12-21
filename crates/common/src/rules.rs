//! Pure business rules for the student checks. No I/O, so they are easy to test.

use crate::models::Student;

pub const STUDENT_NOT_FOUND: &str = "STUDENT_NOT_FOUND";
pub const STUDENT_NOT_ELIGIBLE: &str = "STUDENT_NOT_ELIGIBLE";
pub const TUITION_OUTSTANDING: &str = "TUITION_OUTSTANDING";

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
}
