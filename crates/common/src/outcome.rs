//! Builds the final result of a registration from the planning decisions and
//! the enrolment results (decision D1: per-course partial approval).

use crate::models::{
    CourseRequest, FinalResult, ItemDecision, ItemResult, ItemStatus, RequestStatus,
};

/// Used when a planned course has no enrolment result (should not happen).
pub const ENROLLMENT_RESULT_MISSING: &str = "ENROLLMENT_RESULT_MISSING";

/// - `rejection` set: a request-level rejection (not eligible, tuition, ...).
///   Every requested course is reported as rejected with that reason.
/// - otherwise each decision is final if rejected; an approved decision takes
///   the result of its enrolment, because the transaction can still refuse it
///   (a race for the last seat, the credit counter, ...).
///
/// Status: all approved -> `APPROVED`, some -> `PARTIALLY_APPROVED`, none -> `REJECTED`.
pub fn finalize(
    courses: &[CourseRequest],
    rejection: Option<&str>,
    decisions: &[ItemDecision],
    enrolled: &[ItemResult],
) -> FinalResult {
    if let Some(reason) = rejection {
        return FinalResult {
            status: RequestStatus::Rejected,
            items: courses
                .iter()
                .map(|c| ItemResult {
                    course_id: c.course_id.clone(),
                    section_id: c.section_id.clone(),
                    status: ItemStatus::Rejected,
                    reason: Some(reason.to_string()),
                })
                .collect(),
            rejection_reason: Some(reason.to_string()),
        };
    }

    let items: Vec<ItemResult> = decisions
        .iter()
        .map(|d| match d.status {
            ItemStatus::Rejected => ItemResult {
                course_id: d.course_id.clone(),
                section_id: d.section_id.clone(),
                status: ItemStatus::Rejected,
                reason: d.reason.clone(),
            },
            ItemStatus::Approved => enrolled
                .iter()
                .find(|r| r.course_id == d.course_id)
                .cloned()
                .unwrap_or_else(|| ItemResult {
                    course_id: d.course_id.clone(),
                    section_id: d.section_id.clone(),
                    status: ItemStatus::Rejected,
                    reason: Some(ENROLLMENT_RESULT_MISSING.to_string()),
                }),
        })
        .collect();

    let approved = items
        .iter()
        .filter(|i| i.status == ItemStatus::Approved)
        .count();
    let status = if approved == 0 {
        RequestStatus::Rejected
    } else if approved == items.len() {
        RequestStatus::Approved
    } else {
        RequestStatus::PartiallyApproved
    };

    FinalResult {
        status,
        items,
        rejection_reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(id: &str, status: ItemStatus, reason: Option<&str>) -> ItemDecision {
        ItemDecision {
            course_id: id.into(),
            section_id: "01".into(),
            status,
            reason: reason.map(String::from),
            credits: 3,
            schedule: vec![],
        }
    }

    fn result(id: &str, status: ItemStatus, reason: Option<&str>) -> ItemResult {
        ItemResult {
            course_id: id.into(),
            section_id: "01".into(),
            status,
            reason: reason.map(String::from),
        }
    }

    fn courses(ids: &[&str]) -> Vec<CourseRequest> {
        ids.iter()
            .map(|i| CourseRequest {
                course_id: i.to_string(),
                section_id: "01".into(),
            })
            .collect()
    }

    #[test]
    fn all_approved() {
        let d = [
            decision("A", ItemStatus::Approved, None),
            decision("B", ItemStatus::Approved, None),
        ];
        let e = [
            result("A", ItemStatus::Approved, None),
            result("B", ItemStatus::Approved, None),
        ];
        let out = finalize(&courses(&["A", "B"]), None, &d, &e);
        assert_eq!(out.status, RequestStatus::Approved);
        assert_eq!(out.items.len(), 2);
    }

    #[test]
    fn mixed_result_is_partially_approved() {
        let d = [
            decision("A", ItemStatus::Approved, None),
            decision("B", ItemStatus::Rejected, Some("PREREQUISITE_NOT_MET")),
        ];
        let e = [result("A", ItemStatus::Approved, None)];
        let out = finalize(&courses(&["A", "B"]), None, &d, &e);
        assert_eq!(out.status, RequestStatus::PartiallyApproved);
        assert_eq!(out.items[1].reason.as_deref(), Some("PREREQUISITE_NOT_MET"));
    }

    #[test]
    fn all_rejected_by_planning() {
        let d = [decision("A", ItemStatus::Rejected, Some("CAPACITY_FULL"))];
        let out = finalize(&courses(&["A"]), None, &d, &[]);
        assert_eq!(out.status, RequestStatus::Rejected);
        assert_eq!(out.rejection_reason, None);
    }

    #[test]
    fn transaction_refusal_overrides_an_approved_plan() {
        let d = [decision("A", ItemStatus::Approved, None)];
        let e = [result("A", ItemStatus::Rejected, Some("CAPACITY_FULL"))];
        let out = finalize(&courses(&["A"]), None, &d, &e);
        assert_eq!(out.status, RequestStatus::Rejected);
        assert_eq!(out.items[0].reason.as_deref(), Some("CAPACITY_FULL"));
    }

    #[test]
    fn missing_enrolment_result_is_rejected_not_approved() {
        let d = [decision("A", ItemStatus::Approved, None)];
        let out = finalize(&courses(&["A"]), None, &d, &[]);
        assert_eq!(out.status, RequestStatus::Rejected);
        assert_eq!(
            out.items[0].reason.as_deref(),
            Some(ENROLLMENT_RESULT_MISSING)
        );
    }

    #[test]
    fn request_level_rejection_lists_every_course() {
        let out = finalize(&courses(&["A", "B"]), Some("TUITION_OUTSTANDING"), &[], &[]);
        assert_eq!(out.status, RequestStatus::Rejected);
        assert_eq!(out.rejection_reason.as_deref(), Some("TUITION_OUTSTANDING"));
        assert_eq!(out.items.len(), 2);
        assert!(out
            .items
            .iter()
            .all(|i| i.reason.as_deref() == Some("TUITION_OUTSTANDING")));
    }
}
