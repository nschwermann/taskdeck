//! How sibling items (tasks in a list, subtasks under a parent, lists) are ordered.
//!
//! Each item stores an integer `position`; siblings sort by it ascending. New
//! positions are spaced [`SPACING`] apart, so an item can almost always be
//! placed between two neighbours by taking their midpoint, which touches only
//! the moved row. When two neighbours end up adjacent, the caller re-spaces the
//! whole sibling group with [`respaced`]. That rewrites more rows, but it is
//! rare and the groups are small.
//!
//! Positions are assigned only by the server. Clients say *where* an item goes
//! ("after this one") and never compute numbers themselves.

/// The gap left between freshly spaced siblings.
pub const SPACING: i64 = 1 << 16;

/// The position for an item placed between `prev` and `next`.
///
/// `None` for `prev` means "at the start" and `None` for `next` means "at the
/// end". Returns `None` when no integer fits between the two, and the caller
/// must re-space the group.
pub fn between(prev: Option<i64>, next: Option<i64>) -> Option<i64> {
    match (prev, next) {
        (None, None) => Some(0),
        (Some(prev), None) => prev.checked_add(SPACING),
        (None, Some(next)) => next.checked_sub(SPACING),
        (Some(prev), Some(next)) => {
            let gap = next.checked_sub(prev)?;
            (gap >= 2).then(|| prev + gap / 2)
        }
    }
}

/// Fresh, evenly spaced positions for `count` siblings, in order.
pub fn respaced(count: usize) -> impl Iterator<Item = i64> {
    (0_i64..)
        .step_by(usize::try_from(SPACING).expect("SPACING fits in usize"))
        .take(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_into_an_empty_group() {
        assert_eq!(between(None, None), Some(0));
    }

    #[test]
    fn places_at_either_end() {
        assert_eq!(between(Some(10), None), Some(10 + SPACING));
        assert_eq!(between(None, Some(10)), Some(10 - SPACING));
    }

    #[test]
    fn places_at_the_midpoint() {
        assert_eq!(between(Some(0), Some(SPACING)), Some(SPACING / 2));
        assert_eq!(between(Some(-3), Some(3)), Some(0));
    }

    #[test]
    fn asks_for_a_respace_when_neighbours_touch() {
        assert_eq!(between(Some(4), Some(5)), None);
        assert_eq!(between(Some(4), Some(4)), None);
        assert_eq!(between(Some(i64::MAX), None), None);
        assert_eq!(between(None, Some(i64::MIN)), None);
    }

    #[test]
    fn repeated_midpoints_last_a_while_before_a_respace() {
        // Inserting at the same spot repeatedly halves the gap each time.
        let (mut low, high) = (0, SPACING);
        let mut inserts = 0;
        while let Some(mid) = between(Some(low), Some(high)) {
            low = mid;
            inserts += 1;
        }
        assert_eq!(inserts, 16);
    }

    #[test]
    fn respaced_positions_are_evenly_spread() {
        let positions: Vec<_> = respaced(3).collect();
        assert_eq!(positions, [0, SPACING, 2 * SPACING]);
    }
}
