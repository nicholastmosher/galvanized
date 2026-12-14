//! The reachability ledger: which dialed contacts could not be reached,
//! as pure list bookkeeping the dial flows drive.
//!
//! Unreachable entries keep stable insertion order and are never
//! duplicated; a reached dial (or a removed contact) drops the marker.
//! The redial *cadence* is not yet ruled — this module keeps only the
//! bookkeeping honest and testable; when a cadence policy lands it reads
//! this ledger.

/// Mark an identity unreachable: appended unless already present.
pub fn mark_unreachable(list: &mut Vec<String>, identity_hex: &str) {
    if list.iter().any(|id| id == identity_hex) {
        return;
    }
    list.push(identity_hex.to_string());
}

/// Mark a dial reached: the unreachable marker drops.
pub fn mark_reached(list: &mut Vec<String>, identity_hex: &str) {
    list.retain(|id| id != identity_hex);
}

/// Drop the marker outright (the contact itself is gone).
pub fn forget(list: &mut Vec<String>, identity_hex: &str) {
    list.retain(|id| id != identity_hex);
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aa";
    const B: &str = "bb";

    #[test]
    fn unreachable_marks_are_deduplicated_in_order() {
        let mut list = Vec::new();
        mark_unreachable(&mut list, A);
        mark_unreachable(&mut list, B);
        mark_unreachable(&mut list, A);
        assert_eq!(list, vec![A.to_string(), B.to_string()]);
    }

    #[test]
    fn reached_dials_drop_the_marker() {
        let mut list = vec![A.to_string()];
        mark_reached(&mut list, A);
        assert!(list.is_empty());
        // Reaching an unknown identity is a no-op.
        mark_reached(&mut list, B);
        assert!(list.is_empty());
    }

    #[test]
    fn forget_drops_the_marker_without_other_entries() {
        let mut list = vec![A.to_string(), B.to_string()];
        forget(&mut list, A);
        assert_eq!(list, vec![B.to_string()]);
    }
}
