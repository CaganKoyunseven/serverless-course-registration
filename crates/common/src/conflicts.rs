//! The planning pass: decides, in request order, which requested courses can
//! be enrolled. Pure logic, no I/O (decisions D2, D6, D7 in PLANS.md).
//!
//! Courses are evaluated one by one in the order of the request. A course is
//! rejected for the **first** reason that applies:
//!
//! 1. `DUPLICATE_COURSE_IN_REQUEST`: an earlier entry has the same course (D6)
//! 2. the reason from `check_course` (missing course, prerequisite, ...)
//! 3. `TIMETABLE_CONFLICT`: overlaps an existing enrolment or an earlier approved course
//! 4. `CREDIT_LIMIT_EXCEEDED`: would push the total above `maxCredits`
//!
//! Only approved courses use up time slots and credits, so a rejected course
//! never blocks a later one (D2: request order wins).

use std::collections::HashSet;

use crate::models::{CourseCheck, CourseRequest, EnrolledCourse, ItemDecision, ItemStatus, Slot};
use crate::rules::{CREDIT_LIMIT_EXCEEDED, DUPLICATE_COURSE_IN_REQUEST, TIMETABLE_CONFLICT};

/// Everything the planner needs. `checks[i]` belongs to `courses[i]`.
pub struct PlanInput<'a> {
    pub courses: &'a [CourseRequest],
    pub checks: &'a [CourseCheck],
    pub enrollments: &'a [EnrolledCourse],
    pub registered_credits: u32,
    pub max_credits: u32,
}

/// Minutes since midnight for `HH:MM`, or `None` if the text is malformed.
fn minutes(time: &str) -> Option<u32> {
    let (h, m) = time.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Two slots overlap when they are on the same day and each starts before the
/// other ends. Slots that only touch (one ends at 11:50, the next starts at
/// 11:50) do **not** overlap. A slot with unreadable times counts as
/// overlapping, the safe choice.
pub fn overlaps(a: &Slot, b: &Slot) -> bool {
    if a.day != b.day {
        return false;
    }
    match (
        minutes(&a.start),
        minutes(&a.end),
        minutes(&b.start),
        minutes(&b.end),
    ) {
        (Some(a_start), Some(a_end), Some(b_start), Some(b_end)) => {
            a_start < b_end && b_start < a_end
        }
        _ => true,
    }
}

fn conflicts_with_any(schedule: &[Slot], taken: &[Slot]) -> bool {
    schedule
        .iter()
        .any(|s| taken.iter().any(|t| overlaps(s, t)))
}

fn rejected(course: &CourseRequest, reason: &str) -> ItemDecision {
    ItemDecision {
        course_id: course.course_id.clone(),
        section_id: course.section_id.clone(),
        status: ItemStatus::Rejected,
        reason: Some(reason.to_string()),
        credits: 0,
        schedule: vec![],
    }
}

/// Returns one decision per requested course, in request order.
pub fn resolve(input: &PlanInput) -> Vec<ItemDecision> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut taken: Vec<Slot> = input
        .enrollments
        .iter()
        .flat_map(|e| e.schedule.iter().cloned())
        .collect();
    let mut credits = input.registered_credits;
    let mut decisions = Vec::with_capacity(input.courses.len());

    for (course, check) in input.courses.iter().zip(input.checks) {
        // `insert` returns false when the id was already there.
        let first_time = seen.insert(course.course_id.as_str());

        let decision = if !first_time {
            rejected(course, DUPLICATE_COURSE_IN_REQUEST)
        } else if !check.ok {
            rejected(course, check.reason.as_deref().unwrap_or("CHECK_FAILED"))
        } else if conflicts_with_any(&check.schedule, &taken) {
            rejected(course, TIMETABLE_CONFLICT)
        } else if credits + check.credits > input.max_credits {
            rejected(course, CREDIT_LIMIT_EXCEEDED)
        } else {
            credits += check.credits;
            taken.extend(check.schedule.iter().cloned());
            ItemDecision {
                course_id: course.course_id.clone(),
                section_id: course.section_id.clone(),
                status: ItemStatus::Approved,
                reason: None,
                credits: check.credits,
                schedule: check.schedule.clone(),
            }
        };
        decisions.push(decision);
    }
    decisions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{CAPACITY_FULL, PREREQUISITE_NOT_MET};

    fn slot(day: &str, start: &str, end: &str) -> Slot {
        Slot {
            day: day.into(),
            start: start.into(),
            end: end.into(),
        }
    }

    fn req(id: &str) -> CourseRequest {
        CourseRequest {
            course_id: id.into(),
            section_id: "01".into(),
        }
    }

    fn ok_check(id: &str, credits: u32, schedule: Vec<Slot>) -> CourseCheck {
        CourseCheck {
            course_id: id.into(),
            section_id: "01".into(),
            ok: true,
            reason: None,
            credits,
            schedule,
        }
    }

    fn failed_check(id: &str, reason: &str) -> CourseCheck {
        CourseCheck {
            course_id: id.into(),
            section_id: "01".into(),
            ok: false,
            reason: Some(reason.into()),
            credits: 0,
            schedule: vec![],
        }
    }

    fn run(
        courses: &[CourseRequest],
        checks: &[CourseCheck],
        enrollments: &[EnrolledCourse],
        registered: u32,
        max: u32,
    ) -> Vec<(ItemStatus, Option<String>)> {
        resolve(&PlanInput {
            courses,
            checks,
            enrollments,
            registered_credits: registered,
            max_credits: max,
        })
        .into_iter()
        .map(|d| (d.status, d.reason))
        .collect()
    }

    const APPROVED: (ItemStatus, Option<String>) = (ItemStatus::Approved, None);

    fn rejected_with(reason: &str) -> (ItemStatus, Option<String>) {
        (ItemStatus::Rejected, Some(reason.to_string()))
    }

    #[test]
    fn overlap_boundaries() {
        let base = slot("MON", "09:00", "11:50");
        assert!(overlaps(&base, &slot("MON", "10:00", "12:50")));
        assert!(overlaps(&base, &slot("MON", "09:00", "11:50")));
        assert!(overlaps(&base, &slot("MON", "10:00", "10:30"))); // contained
        assert!(!overlaps(&base, &slot("MON", "11:50", "13:00"))); // touching
        assert!(!overlaps(&base, &slot("MON", "08:00", "09:00"))); // touching
        assert!(!overlaps(&base, &slot("TUE", "09:00", "11:50"))); // other day
    }

    #[test]
    fn unreadable_time_counts_as_overlap() {
        assert!(overlaps(
            &slot("MON", "9", "11"),
            &slot("MON", "13:00", "14:00")
        ));
        assert!(overlaps(
            &slot("MON", "25:00", "26:00"),
            &slot("MON", "13:00", "14:00")
        ));
    }

    #[test]
    fn independent_courses_are_all_approved() {
        let courses = [req("A"), req("B")];
        let checks = [
            ok_check("A", 3, vec![slot("MON", "09:00", "11:50")]),
            ok_check("B", 3, vec![slot("TUE", "09:00", "11:50")]),
        ];
        assert_eq!(run(&courses, &checks, &[], 0, 18), [APPROVED, APPROVED]);
    }

    #[test]
    fn earlier_course_wins_a_timetable_conflict() {
        let courses = [req("A"), req("B")];
        let checks = [
            ok_check("A", 3, vec![slot("MON", "09:00", "11:50")]),
            ok_check("B", 3, vec![slot("MON", "10:00", "12:50")]),
        ];
        assert_eq!(
            run(&courses, &checks, &[], 0, 18),
            [APPROVED, rejected_with(TIMETABLE_CONFLICT)]
        );
        // Reversed order: now B wins and A loses.
        let courses = [req("B"), req("A")];
        let checks = [checks[1].clone(), checks[0].clone()];
        assert_eq!(
            run(&courses, &checks, &[], 0, 18),
            [APPROVED, rejected_with(TIMETABLE_CONFLICT)]
        );
    }

    #[test]
    fn touching_slots_do_not_conflict() {
        let courses = [req("A"), req("B")];
        let checks = [
            ok_check("A", 3, vec![slot("MON", "09:00", "11:50")]),
            ok_check("B", 3, vec![slot("MON", "11:50", "14:40")]),
        ];
        assert_eq!(run(&courses, &checks, &[], 0, 18), [APPROVED, APPROVED]);
    }

    #[test]
    fn existing_enrolment_blocks_overlapping_course() {
        let existing = [EnrolledCourse {
            course_id: "X".into(),
            section_id: "01".into(),
            credits: 3,
            schedule: vec![slot("MON", "09:00", "11:50")],
        }];
        let courses = [req("A")];
        let checks = [ok_check("A", 3, vec![slot("MON", "10:00", "12:50")])];
        assert_eq!(
            run(&courses, &checks, &existing, 3, 18),
            [rejected_with(TIMETABLE_CONFLICT)]
        );
    }

    #[test]
    fn credit_limit_cuts_off_later_courses() {
        // Limit 9, three credits each: the fourth course does not fit.
        let ids = ["A", "B", "C", "D"];
        let courses: Vec<_> = ids.iter().map(|i| req(i)).collect();
        let checks: Vec<_> = ids.iter().map(|i| ok_check(i, 3, vec![])).collect();
        assert_eq!(
            run(&courses, &checks, &[], 0, 9),
            [
                APPROVED,
                APPROVED,
                APPROVED,
                rejected_with(CREDIT_LIMIT_EXCEEDED)
            ]
        );
    }

    #[test]
    fn already_registered_credits_count_towards_the_limit() {
        let courses = [req("A")];
        let checks = [ok_check("A", 3, vec![])];
        assert_eq!(
            run(&courses, &checks, &[], 16, 18),
            [rejected_with(CREDIT_LIMIT_EXCEEDED)]
        );
        assert_eq!(run(&courses, &checks, &[], 15, 18), [APPROVED]);
    }

    #[test]
    fn rejected_course_does_not_use_up_credits() {
        // B is rejected (prerequisite), so C still fits within the limit of 6.
        let courses = [req("A"), req("B"), req("C")];
        let checks = [
            ok_check("A", 3, vec![]),
            failed_check("B", PREREQUISITE_NOT_MET),
            ok_check("C", 3, vec![]),
        ];
        assert_eq!(
            run(&courses, &checks, &[], 0, 6),
            [APPROVED, rejected_with(PREREQUISITE_NOT_MET), APPROVED]
        );
    }

    #[test]
    fn rejected_course_does_not_block_a_later_overlap() {
        let courses = [req("A"), req("B")];
        let checks = [
            failed_check("A", CAPACITY_FULL),
            ok_check("B", 3, vec![slot("MON", "09:00", "11:50")]),
        ];
        assert_eq!(
            run(&courses, &checks, &[], 0, 18),
            [rejected_with(CAPACITY_FULL), APPROVED]
        );
    }

    #[test]
    fn same_course_twice_keeps_only_the_first() {
        let first = CourseRequest {
            course_id: "A".into(),
            section_id: "01".into(),
        };
        let second = CourseRequest {
            course_id: "A".into(),
            section_id: "02".into(),
        };
        let courses = [first, second];
        let checks = [ok_check("A", 3, vec![]), ok_check("A", 3, vec![])];
        assert_eq!(
            run(&courses, &checks, &[], 0, 18),
            [APPROVED, rejected_with(DUPLICATE_COURSE_IN_REQUEST)]
        );
    }

    #[test]
    fn duplicate_after_a_rejected_first_is_still_a_duplicate() {
        let courses = [req("A"), req("A")];
        let checks = [failed_check("A", CAPACITY_FULL), ok_check("A", 3, vec![])];
        assert_eq!(
            run(&courses, &checks, &[], 0, 18),
            [
                rejected_with(CAPACITY_FULL),
                rejected_with(DUPLICATE_COURSE_IN_REQUEST)
            ]
        );
    }

    #[test]
    fn approved_decision_carries_credits_and_schedule() {
        let courses = [req("A")];
        let sched = vec![slot("MON", "09:00", "11:50")];
        let checks = [ok_check("A", 3, sched.clone())];
        let out = resolve(&PlanInput {
            courses: &courses,
            checks: &checks,
            enrollments: &[],
            registered_credits: 0,
            max_credits: 18,
        });
        assert_eq!(out[0].credits, 3);
        assert_eq!(out[0].schedule, sched);
    }
}
