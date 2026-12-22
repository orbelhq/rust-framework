use std::cmp::Ordering;
use std::ops::{Bound, RangeBounds};

use sea_query::{BinOper, Value};

/// Keeps the models whose column compares so with the value. A missing value compares with nothing, as in SQL.
#[derive(Debug, Clone)]
pub(super) struct Filter {
    pub(super) column: &'static str,
    pub(super) comparison: Comparison,
    pub(super) value: Value,
}

/// A comparison of a column with a value: its operator in SQL, and the orders of the two that it accepts in memory.
#[derive(Debug, Clone, Copy)]
pub(super) struct Comparison {
    pub(super) operator: BinOper,
    pub(super) accepted: &'static [Ordering],
}

impl Comparison {
    pub(super) const EQUAL: Self = Self { operator: BinOper::Equal, accepted: &[Ordering::Equal] };
    const AT_LEAST: Self =
        Self { operator: BinOper::GreaterThanOrEqual, accepted: &[Ordering::Equal, Ordering::Greater] };
    const ABOVE: Self = Self { operator: BinOper::GreaterThan, accepted: &[Ordering::Greater] };
    const AT_MOST: Self = Self { operator: BinOper::SmallerThanOrEqual, accepted: &[Ordering::Less, Ordering::Equal] };
    const BELOW: Self = Self { operator: BinOper::SmallerThan, accepted: &[Ordering::Less] };
}

/// A filter for each end of the range that has one.
pub(super) fn within<V: Clone + Into<Value>>(
    column: &'static str,
    range: &impl RangeBounds<V>,
) -> impl Iterator<Item = Filter> {
    let start = end(range.start_bound().cloned().map(Into::into), Comparison::AT_LEAST, Comparison::ABOVE);
    let end = end(range.end_bound().cloned().map(Into::into), Comparison::AT_MOST, Comparison::BELOW);

    [start, end].into_iter().flatten().map(move |(comparison, value)| Filter { column, comparison, value })
}

fn end(bound: Bound<Value>, included: Comparison, excluded: Comparison) -> Option<(Comparison, Value)> {
    match bound {
        Bound::Included(value) => Some((included, value)),
        Bound::Excluded(value) => Some((excluded, value)),
        Bound::Unbounded => None,
    }
}
