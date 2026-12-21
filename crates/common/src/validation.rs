//! Structural validation of a registration request (no database needed).

use crate::models::RegistrationRequest;

pub const MAX_COURSES: usize = 8;

/// Returns `Err(reason)` with a short machine-readable reason, or `Ok(())`.
pub fn validate_request(req: &RegistrationRequest, active_semester: &str) -> Result<(), String> {
    if !is_id(&req.registration_id) {
        return Err("INVALID_REQUEST: registrationId".into());
    }
    if !is_id(&req.student_id) {
        return Err("INVALID_REQUEST: studentId".into());
    }
    if req.semester != active_semester {
        return Err("INVALID_SEMESTER".into());
    }
    if req.courses.is_empty() || req.courses.len() > MAX_COURSES {
        return Err("INVALID_REQUEST: courses".into());
    }
    if req
        .courses
        .iter()
        .any(|c| !is_id(&c.course_id) || !is_id(&c.section_id))
    {
        return Err("INVALID_REQUEST: course entry".into());
    }
    Ok(())
}

/// IDs are 1-32 characters of `A-Z a-z 0-9 - _`.
fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CourseRequest;

    fn valid() -> RegistrationRequest {
        RegistrationRequest {
            registration_id: "REG-1001".into(),
            student_id: "STU-101".into(),
            semester: "2026-FALL".into(),
            courses: vec![CourseRequest {
                course_id: "SE4458".into(),
                section_id: "01".into(),
            }],
            simulate_failure: None,
        }
    }

    #[test]
    fn accepts_valid_request() {
        assert_eq!(validate_request(&valid(), "2026-FALL"), Ok(()));
    }

    #[test]
    fn rejects_wrong_semester() {
        assert_eq!(
            validate_request(&valid(), "2027-SPRING"),
            Err("INVALID_SEMESTER".into())
        );
    }

    #[test]
    fn rejects_empty_courses() {
        let mut r = valid();
        r.courses.clear();
        assert!(validate_request(&r, "2026-FALL").is_err());
    }

    #[test]
    fn rejects_too_many_courses() {
        let mut r = valid();
        r.courses = (0..=MAX_COURSES)
            .map(|i| CourseRequest {
                course_id: format!("C{i}"),
                section_id: "01".into(),
            })
            .collect();
        assert!(validate_request(&r, "2026-FALL").is_err());
    }

    #[test]
    fn rejects_bad_id_characters() {
        let mut r = valid();
        r.student_id = "S 1001; drop".into();
        assert!(validate_request(&r, "2026-FALL").is_err());
    }
}
