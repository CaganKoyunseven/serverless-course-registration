//! Pure helpers for `enroll_course`: reading why a transaction was cancelled.

use crate::rules::{ALREADY_ENROLLED, CAPACITY_FULL, CREDIT_LIMIT_EXCEEDED};

/// DynamoDB code for a failed condition expression.
pub const CONDITION_FAILED: &str = "ConditionalCheckFailed";

/// What a cancelled `TransactWriteItems` means for the enrolment.
#[derive(Debug, PartialEq, Eq)]
pub enum Cancellation {
    /// The enrolment already exists **from this same registration**: an
    /// earlier attempt succeeded, so this retry counts as success.
    AlreadyDone,
    /// A business rule refused it; nothing was written.
    Rejected(&'static str),
    /// Anything else (throttling, a conflicting transaction): retry later.
    Transient,
}

/// `codes` are the cancellation codes of the three transaction items, in this
/// order: `Enrollments` put, `Sections` update, `StudentSemesters` update.
/// `existing_registration` is the `registrationId` of the enrolment that
/// blocked the put, if there was one.
pub fn classify_cancellation(
    codes: &[Option<&str>],
    existing_registration: Option<&str>,
    registration_id: &str,
) -> Cancellation {
    let failed = |index: usize| codes.get(index).copied().flatten() == Some(CONDITION_FAILED);

    if failed(0) {
        if existing_registration == Some(registration_id) {
            Cancellation::AlreadyDone
        } else {
            Cancellation::Rejected(ALREADY_ENROLLED)
        }
    } else if failed(1) {
        Cancellation::Rejected(CAPACITY_FULL)
    } else if failed(2) {
        Cancellation::Rejected(CREDIT_LIMIT_EXCEEDED)
    } else {
        Cancellation::Transient
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAILED: Option<&str> = Some(CONDITION_FAILED);
    const NONE: Option<&str> = Some("None");

    #[test]
    fn maps_each_failed_condition() {
        assert_eq!(
            classify_cancellation(&[FAILED, NONE, NONE], Some("REG-OTHER"), "REG-1"),
            Cancellation::Rejected(ALREADY_ENROLLED)
        );
        assert_eq!(
            classify_cancellation(&[NONE, FAILED, NONE], None, "REG-1"),
            Cancellation::Rejected(CAPACITY_FULL)
        );
        assert_eq!(
            classify_cancellation(&[NONE, NONE, FAILED], None, "REG-1"),
            Cancellation::Rejected(CREDIT_LIMIT_EXCEEDED)
        );
    }

    #[test]
    fn same_registration_is_idempotent_success() {
        assert_eq!(
            classify_cancellation(&[FAILED, FAILED, NONE], Some("REG-1"), "REG-1"),
            Cancellation::AlreadyDone
        );
    }

    #[test]
    fn other_cancellations_are_transient() {
        let conflict = Some("TransactionConflict");
        assert_eq!(
            classify_cancellation(&[conflict, NONE, NONE], None, "REG-1"),
            Cancellation::Transient
        );
        assert_eq!(
            classify_cancellation(&[], None, "REG-1"),
            Cancellation::Transient
        );
    }
}
