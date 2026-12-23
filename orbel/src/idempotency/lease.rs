use std::time::Duration;

/// How long the key of a request whose process was killed stays taken, in seconds.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lease(i64);

impl Lease {
    pub(crate) const DEFAULT: Duration = Duration::from_mins(1);

    /// One second at least: a request without a lease would lose its key before it holds it. At most what 32 bits
    /// count, 136 years: the end of the lease is added to the time in a column of 64 bits.
    pub(crate) fn new(length: Duration) -> Self {
        Self(u32::try_from(length.as_secs()).unwrap_or(u32::MAX).max(1).into())
    }

    /// The moment that it ends, when it starts now.
    pub(super) const fn end(self, now: i64) -> i64 {
        now.saturating_add(self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Lease;

    #[test]
    fn ends_after_now_at_a_time_that_a_column_holds() {
        let ends = [Duration::ZERO, Duration::from_secs(40), Duration::MAX].map(|length| Lease::new(length).end(100));

        assert_eq!(ends, [101, 140, 100 + i64::from(u32::MAX)]);
    }
}
