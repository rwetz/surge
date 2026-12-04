// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! A log-linear latency histogram in the style of HdrHistogram.
//!
//! Values (microseconds) are bucketed by their top `SUB_BITS + 1` significant
//! bits, so every bucket is within 1/128 (< 0.8%) of the values it holds, at a
//! fixed 30 KB per histogram. Recording is one array increment; merging is an
//! element-wise add, which is what lets every connection keep its own
//! histogram and the collector combine them without locks on the hot path.

const SUB_BITS: u32 = 7;
const SUB: u64 = 1 << SUB_BITS;
/// Largest value tracked exactly enough; larger values are clamped. 2^36 µs is
/// about 19 hours, far beyond any request timeout.
const MAX_BITS: u32 = 36;
pub const MAX_TRACKABLE: u64 = (1 << MAX_BITS) - 1;
const BUCKETS: usize = ((MAX_BITS - SUB_BITS + 1) as u64 * SUB) as usize;

#[derive(Clone)]
pub struct Histogram {
    counts: Box<[u64]>,
    total: u64,
    min: u64,
    max: u64,
    sum: u128,
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Histogram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Histogram")
            .field("total", &self.total)
            .field("min", &self.min())
            .field("max", &self.max)
            .finish()
    }
}

fn index(v: u64) -> usize {
    if v < 2 * SUB {
        return v as usize;
    }
    let msb = 63 - v.leading_zeros();
    let shift = msb - SUB_BITS;
    let sub = (v >> shift) - SUB;
    ((shift as u64 + 1) * SUB + sub) as usize
}

/// The highest value that lands in bucket `idx`.
fn highest(idx: usize) -> u64 {
    let idx = idx as u64;
    if idx < 2 * SUB {
        return idx;
    }
    let shift = idx / SUB - 1;
    let sub = idx % SUB;
    ((SUB + sub) << shift) + (1 << shift) - 1
}

impl Histogram {
    pub fn new() -> Self {
        Self {
            counts: vec![0; BUCKETS].into_boxed_slice(),
            total: 0,
            min: u64::MAX,
            max: 0,
            sum: 0,
        }
    }

    pub fn record(&mut self, micros: u64) {
        let v = micros.min(MAX_TRACKABLE);
        self.counts[index(v)] += 1;
        self.total += 1;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.sum += v as u128;
    }

    pub fn merge(&mut self, other: &Histogram) {
        if other.total == 0 {
            return;
        }
        for (a, b) in self.counts.iter_mut().zip(other.counts.iter()) {
            *a += *b;
        }
        self.total += other.total;
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.sum += other.sum;
    }

    pub fn reset(&mut self) {
        if self.total == 0 {
            return;
        }
        self.counts.fill(0);
        self.total = 0;
        self.min = u64::MAX;
        self.max = 0;
        self.sum = 0;
    }

    pub fn len(&self) -> u64 {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn min(&self) -> u64 {
        if self.total == 0 { 0 } else { self.min }
    }

    pub fn max(&self) -> u64 {
        self.max
    }

    pub fn mean(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.sum as f64 / self.total as f64
        }
    }

    /// The value at quantile `q` (0.0 to 1.0): the highest value in the
    /// bucket holding the `ceil(q * n)`-th sample, never above the true max.
    pub fn quantile(&self, q: f64) -> u64 {
        if self.total == 0 {
            return 0;
        }
        if q <= 0.0 {
            return self.min;
        }
        let rank = ((q.min(1.0) * self.total as f64).ceil() as u64).max(1);
        let mut seen = 0;
        for (i, &c) in self.counts.iter().enumerate() {
            seen += c;
            if seen >= rank {
                return highest(i).min(self.max);
            }
        }
        self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_are_contiguous_and_tight() {
        for v in [
            0u64,
            1,
            127,
            128,
            255,
            256,
            257,
            1_000,
            65_535,
            999_999,
            MAX_TRACKABLE,
        ] {
            let i = index(v);
            assert!(highest(i) >= v, "v={v}");
            if i > 0 {
                assert!(highest(i - 1) < v, "v={v} overlaps the previous bucket");
            }
            let err = (highest(i) - v) as f64 / v.max(1) as f64;
            assert!(err < 1.0 / 128.0, "v={v} err={err}");
        }
        assert_eq!(index(MAX_TRACKABLE), BUCKETS - 1);
    }

    #[test]
    fn quantiles_and_merge() {
        let (mut a, mut b) = (Histogram::new(), Histogram::new());
        for v in 1..=5_000u64 {
            a.record(v);
        }
        for v in 5_001..=10_000u64 {
            b.record(v);
        }
        a.merge(&b);
        assert_eq!(a.len(), 10_000);
        assert_eq!(a.min(), 1);
        assert_eq!(a.max(), 10_000);
        for (q, want) in [
            (0.5, 5_000.0),
            (0.99, 9_900.0),
            (0.999, 9_990.0),
            (1.0, 10_000.0),
        ] {
            let got = a.quantile(q) as f64;
            assert!((got - want).abs() / want < 0.01, "q={q} got={got}");
        }
        a.record(u64::MAX);
        assert_eq!(a.max(), MAX_TRACKABLE);
    }
}
