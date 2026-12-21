//! The registration summary report (decision D8: one semester, cumulative).
//!
//! Pure logic: the Lambda reads the data, this module counts it.

use serde::{Deserialize, Serialize};

use crate::models::{RequestStatus, Section};

/// The only fields of a `Registrations` record the report needs.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationSummary {
    pub status: RequestStatus,
    #[serde(default)]
    pub duplicate_attempts: u32,
}

/// Request counts. `processed` is every request that is not still `PROCESSING`.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub processed: u32,
    pub approved: u32,
    pub partially_approved: u32,
    pub rejected: u32,
    pub failed: u32,
    pub processing: u32,
    pub duplicate_attempts: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionUsage {
    pub course_id: String,
    pub section_id: String,
    pub enrolled: u32,
    pub capacity: u32,
    pub remaining: u32,
    /// `enrolled / capacity * 100`, rounded to one decimal; 0 if capacity is 0.
    pub occupancy_percent: f64,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionRef {
    pub course_id: String,
    pub section_id: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub semester: String,
    pub generated_at: String,
    pub totals: Totals,
    pub sections: Vec<SectionUsage>,
    pub full_sections: Vec<SectionRef>,
}

fn totals(registrations: &[RegistrationSummary]) -> Totals {
    let mut t = Totals::default();
    for r in registrations {
        t.duplicate_attempts += r.duplicate_attempts;
        match r.status {
            RequestStatus::Processing => t.processing += 1,
            RequestStatus::Approved => t.approved += 1,
            RequestStatus::PartiallyApproved => t.partially_approved += 1,
            RequestStatus::Rejected => t.rejected += 1,
            RequestStatus::Failed => t.failed += 1,
        }
    }
    t.processed = t.approved + t.partially_approved + t.rejected + t.failed;
    t
}

fn usage(section: &Section) -> SectionUsage {
    let occupancy = if section.max_capacity == 0 {
        0.0
    } else {
        (f64::from(section.enrolled_count) / f64::from(section.max_capacity) * 1000.0).round()
            / 10.0
    };
    SectionUsage {
        course_id: section.course_id.clone(),
        section_id: section.section_id.clone(),
        enrolled: section.enrolled_count,
        capacity: section.max_capacity,
        remaining: section.max_capacity.saturating_sub(section.enrolled_count),
        occupancy_percent: occupancy,
    }
}

/// Builds the report. An empty semester gives all zeros and empty lists.
pub fn build(
    semester: &str,
    registrations: &[RegistrationSummary],
    sections: &[Section],
    generated_at: String,
) -> Report {
    let sections: Vec<SectionUsage> = sections.iter().map(usage).collect();
    let full_sections = sections
        .iter()
        .filter(|s| s.capacity > 0 && s.enrolled >= s.capacity)
        .map(|s| SectionRef {
            course_id: s.course_id.clone(),
            section_id: s.section_id.clone(),
        })
        .collect();
    Report {
        semester: semester.to_string(),
        generated_at,
        totals: totals(registrations),
        sections,
        full_sections,
    }
}

/// `2026-12-21T10:00:55.229Z` -> `20261221T100055Z`, safe in file names.
pub fn file_stamp(iso: &str) -> String {
    let compact: String = iso
        .chars()
        .take(19)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    format!("{compact}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registration(status: RequestStatus, duplicates: u32) -> RegistrationSummary {
        RegistrationSummary {
            status,
            duplicate_attempts: duplicates,
        }
    }

    fn section(course: &str, id: &str, enrolled: u32, capacity: u32) -> Section {
        Section {
            course_id: course.into(),
            section_id: id.into(),
            semester: "2026-FALL".into(),
            max_capacity: capacity,
            enrolled_count: enrolled,
            schedule: vec![],
        }
    }

    #[test]
    fn empty_semester_gives_zeros() {
        let report = build("2026-FALL", &[], &[], "t".into());
        assert_eq!(report.totals, Totals::default());
        assert!(report.sections.is_empty());
        assert!(report.full_sections.is_empty());
        assert_eq!(report.semester, "2026-FALL");
    }

    #[test]
    fn counts_each_status() {
        use RequestStatus::*;
        let regs = [
            registration(Approved, 0),
            registration(Approved, 2),
            registration(PartiallyApproved, 0),
            registration(Rejected, 1),
            registration(Failed, 0),
            registration(Processing, 0),
        ];
        let t = build("s", &regs, &[], "t".into()).totals;
        assert_eq!(t.approved, 2);
        assert_eq!(t.partially_approved, 1);
        assert_eq!(t.rejected, 1);
        assert_eq!(t.failed, 1);
        assert_eq!(t.processing, 1);
        assert_eq!(
            t.processed, 5,
            "requests still PROCESSING are not processed yet"
        );
        assert_eq!(t.duplicate_attempts, 3);
    }

    #[test]
    fn section_usage_and_full_sections() {
        let sections = [
            section("SE4402", "01", 1, 40),
            section("SE4402", "02", 2, 2),
            section("SE3320", "01", 0, 1),
        ];
        let report = build("s", &[], &sections, "t".into());
        assert_eq!(report.sections[0].remaining, 39);
        assert_eq!(report.sections[0].occupancy_percent, 2.5);
        assert_eq!(report.sections[1].occupancy_percent, 100.0);
        assert_eq!(report.sections[2].occupancy_percent, 0.0);
        assert_eq!(
            report.full_sections,
            [SectionRef {
                course_id: "SE4402".into(),
                section_id: "02".into()
            }]
        );
    }

    #[test]
    fn occupancy_is_rounded_to_one_decimal() {
        let report = build("s", &[], &[section("A", "01", 1, 3)], "t".into());
        assert_eq!(report.sections[0].occupancy_percent, 33.3);
    }

    #[test]
    fn zero_capacity_section_is_never_full_and_has_no_division_error() {
        let report = build("s", &[], &[section("A", "01", 0, 0)], "t".into());
        assert_eq!(report.sections[0].occupancy_percent, 0.0);
        assert!(report.full_sections.is_empty());
    }

    #[test]
    fn overbooked_section_has_zero_remaining() {
        let report = build("s", &[], &[section("A", "01", 5, 4)], "t".into());
        assert_eq!(report.sections[0].remaining, 0);
        assert_eq!(report.full_sections.len(), 1);
    }

    #[test]
    fn file_stamp_has_no_separators() {
        assert_eq!(file_stamp("2026-12-21T10:00:55.229Z"), "20261221T100055Z");
    }
}
