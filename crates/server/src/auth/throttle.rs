//! Process-wide token buckets for passkey requests and QR pairings.
use std::time::Duration;

use tokio::time::Instant;

use crate::problem::RetryAfter;

/// The limits of the throttle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrottleLimits {
    /// The largest number of tokens. At least one.
    pub capacity: u32,
    /// The time for one new token. At least one second.
    pub refill: Duration,
}

/// The bucket arithmetic, apart from the clock and the lock, so the tests
/// can check it with any time sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    limits: ThrottleLimits,
    tokens: u32,
    /// The time from which the next token grows.
    since: Instant,
}

impl Bucket {
    /// A full bucket at `now`.
    #[must_use]
    pub fn new(limits: ThrottleLimits, now: Instant) -> Self {
        let limits = ThrottleLimits {
            capacity: limits.capacity.max(1),
            refill: limits.refill.max(Duration::from_secs(1)),
        };
        Self {
            limits,
            tokens: limits.capacity,
            since: now,
        }
    }

    /// Takes one token at `now`, or returns the time to wait for the next
    /// token. A time before the last call counts as the last call.
    ///
    /// # Errors
    ///
    /// Returns the wait in whole seconds, rounded up, from 1 to
    /// [`RetryAfter::MAX_SECONDS`], when the bucket is empty.
    pub fn take(&mut self, now: Instant) -> Result<(), u32> {
        self.refill(now);
        if self.tokens > 0 {
            self.tokens -= 1;
            if self.tokens + 1 == self.limits.capacity {
                // The bucket was full, so no time has grown a token yet.
                self.since = now.max(self.since);
            }
            return Ok(());
        }
        let grown = now.saturating_duration_since(self.since);
        let wait = self.limits.refill.saturating_sub(grown);
        Err(retry_after(wait))
    }

    fn refill(&mut self, now: Instant) {
        if self.tokens >= self.limits.capacity {
            return;
        }
        let elapsed = now.saturating_duration_since(self.since);
        let refill_nanos = self.limits.refill.as_nanos().max(1);
        let grown = elapsed.as_nanos() / refill_nanos;
        let room = self.limits.capacity - self.tokens;
        let added = u32::try_from(grown).unwrap_or(u32::MAX).min(room);
        self.tokens += added;
        if self.tokens >= self.limits.capacity {
            self.since = now;
        } else {
            // `added` is below the capacity, so the product fits.
            self.since += self.limits.refill * added;
        }
    }
}

/// Whole seconds, rounded up, from 1 to the largest `Retry-After`.
fn retry_after(wait: Duration) -> u32 {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    u32::try_from(seconds)
        .unwrap_or(RetryAfter::MAX_SECONDS)
        .clamp(1, RetryAfter::MAX_SECONDS)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const REFILL: Duration = Duration::from_secs(12);

    #[tokio::test(start_paused = true)]
    async fn five_attempts_pass_then_one_each_twelve_seconds() {
        let start = Instant::now();
        let mut bucket = Bucket::new(
            ThrottleLimits {
                capacity: 5,
                refill: REFILL,
            },
            start,
        );
        for _ in 0..5 {
            assert_eq!(bucket.take(start), Ok(()));
        }
        assert_eq!(bucket.take(start), Err(12));
        let later = start + Duration::from_millis(4_500);
        // 7.5 s are left; the wait rounds up.
        assert_eq!(bucket.take(later), Err(8));
        assert_eq!(bucket.take(start + REFILL), Ok(()));
        assert_eq!(bucket.take(start + REFILL), Err(12));
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_pause_fills_the_bucket_only_to_its_capacity() {
        let start = Instant::now();
        let mut bucket = Bucket::new(
            ThrottleLimits {
                capacity: 5,
                refill: REFILL,
            },
            start,
        );
        for _ in 0..5 {
            bucket.take(start).unwrap();
        }
        let much_later = start + Duration::from_hours(24);
        for _ in 0..5 {
            assert_eq!(bucket.take(much_later), Ok(()));
        }
        assert!(bucket.take(much_later).is_err());
    }

    #[test]
    fn retry_after_rounds_up_and_stays_in_bounds() {
        assert_eq!(retry_after(Duration::ZERO), 1);
        assert_eq!(retry_after(Duration::from_millis(1)), 1);
        assert_eq!(retry_after(Duration::from_millis(1_001)), 2);
        assert_eq!(retry_after(Duration::from_secs(12)), 12);
        assert_eq!(
            retry_after(Duration::from_hours(240)),
            RetryAfter::MAX_SECONDS
        );
        assert!(RetryAfter::from_seconds(retry_after(Duration::ZERO)).is_some());
    }

    proptest! {
        /// For any attempt times: the granted attempts up to a time `t`
        /// never exceed the capacity plus one per refill period, and each
        /// refusal names a wait after which an attempt passes.
        #[test]
        fn the_bucket_bounds_attempts_and_its_wait_is_exact(
            gaps in proptest::collection::vec(0_u64..30_000, 1..200),
            capacity in 1_u32..8,
            refill_secs in 1_u64..30,
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .start_paused(true)
                .build()
                .unwrap();
            runtime.block_on(async move {
                let limits = ThrottleLimits { capacity, refill: Duration::from_secs(refill_secs) };
                let start = Instant::now();
                let mut bucket = Bucket::new(limits, start);
                let mut now = start;
                let mut granted = 0_u64;
                for gap in gaps {
                    now += Duration::from_millis(gap);
                    match bucket.take(now) {
                        Ok(()) => granted += 1,
                        Err(wait) => {
                            let mut probe = bucket;
                            assert!(RetryAfter::from_seconds(wait).is_some());
                            let at = now + Duration::from_secs(u64::from(wait));
                            assert!(probe.take(at).is_ok(), "the named wait must be enough");
                            if wait > 1 {
                                let mut early = bucket;
                                let before = at - Duration::from_secs(1);
                                assert!(early.take(before).is_err(), "the wait must not be one second too long");
                            }
                        }
                    }
                    let elapsed = (now - start).as_secs();
                    let bound = u64::from(capacity) + elapsed / refill_secs;
                    assert!(granted <= bound, "{granted} > {bound}");
                }
            });
        }
    }
}
