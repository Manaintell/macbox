//! Summary statistics in the style of hyperfine.
//!
//! - `mean`, sample `stddev` (n − 1 denominator; `None` for n < 2), `median` (mean of the two
//!   middle values for even n), `min`, `max`.
//! - `p95`: nearest-rank 95th percentile, reported **only when n ≥ 20** ([`P95_MIN_SAMPLES`]);
//!   otherwise `None` (serialized as `null`). p95 is a macbox addition, not part of hyperfine
//!   (docs/research/bench-methods.md:28).
//! - Outliers: modified Z-score `(x − median) / MAD` with threshold [`OUTLIER_THRESHOLD`]
//!   = 1.4826 × 10, exactly as hyperfine's `src/outlier_detection.rs` and
//!   `src/quantity/statistics.rs::modified_zscores_f64` (fetched from sharkdp/hyperfine master).
//!   As in hyperfine, a MAD of 0 is replaced by `f64::EPSILON`, so when more than half of the
//!   samples are identical every differing sample is an outlier. Outliers are flagged, never
//!   dropped.
//!
//! All functions are total: empty input yields `None`, and no NaN / infinity is ever produced
//! from finite input (non-finite input values are ignored).

use serde::{Deserialize, Serialize};

/// Minimum modified Z-score for a sample to count as an outlier (hyperfine's constant:
/// 1.4826 converts MAD to a standard-deviation estimate, 10 is the number of deviations).
pub const OUTLIER_THRESHOLD: f64 = 1.4826 * 10.0;

/// Minimum number of samples before [`Stats::p95`] is reported.
pub const P95_MIN_SAMPLES: usize = 20;

/// Summary of one scenario's measured values (in the scenario's unit, e.g. milliseconds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// Number of samples summarized.
    pub n: usize,
    pub mean: f64,
    /// Sample standard deviation (n − 1). `None` when n < 2.
    pub stddev: Option<f64>,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    /// Nearest-rank 95th percentile; `None` unless n ≥ [`P95_MIN_SAMPLES`].
    pub p95: Option<f64>,
    /// Median absolute deviation from the median (unscaled).
    pub mad: f64,
    /// Indices (into the summarized sample slice) of outliers by modified Z-score.
    pub outliers: Vec<usize>,
}

/// Median of `xs` (any order). `None` for empty input.
pub fn median(xs: &[f64]) -> Option<f64> {
    let mut v: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let mid = n / 2;
    if n & 1 == 0 {
        Some(midpoint(v[mid - 1], v[mid]))
    } else {
        Some(v[mid])
    }
}

/// Overflow-safe midpoint of two finite values.
fn midpoint(a: f64, b: f64) -> f64 {
    let m = (a + b) / 2.0;
    if m.is_finite() {
        m
    } else {
        a / 2.0 + b / 2.0
    }
}

/// Arithmetic mean. `None` for empty input.
pub fn mean(xs: &[f64]) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    // Incremental mean: cannot overflow for finite input of the same sign magnitude.
    let mut m = 0.0;
    for (k, x) in xs.iter().enumerate() {
        m += (x - m) / (k + 1) as f64;
    }
    Some(m)
}

/// Sample standard deviation (n − 1 denominator). `None` for n < 2.
pub fn stddev(xs: &[f64]) -> Option<f64> {
    if xs.len() < 2 {
        return None;
    }
    let m = mean(xs)?;
    let ss: f64 = xs.iter().map(|x| (x - m) * (x - m)).sum();
    let sd = (ss / (xs.len() - 1) as f64).sqrt();
    sd.is_finite().then_some(sd)
}

/// Nearest-rank percentile `p` in (0, 100]: the value at rank ⌈p/100 · n⌉ of the sorted data.
/// `None` for empty input or `p` outside (0, 100].
pub fn percentile_nearest_rank(xs: &[f64], p: f64) -> Option<f64> {
    if xs.is_empty() || !(p > 0.0 && p <= 100.0) {
        return None;
    }
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    let rank = ((p / 100.0) * v.len() as f64).ceil() as usize;
    let idx = rank.clamp(1, v.len()) - 1;
    v.get(idx).copied()
}

/// Median absolute deviation from the median (unscaled). `None` for empty input.
pub fn mad(xs: &[f64]) -> Option<f64> {
    let med = median(xs)?;
    let dev: Vec<f64> = xs.iter().map(|x| (x - med).abs()).collect();
    median(&dev)
}

/// Modified Z-scores `(x − median) / MAD`, with MAD = 0 replaced by `f64::EPSILON`
/// (hyperfine `modified_zscores_f64`). Empty input gives an empty vector.
pub fn modified_zscores(xs: &[f64]) -> Vec<f64> {
    let (Some(med), Some(m)) = (median(xs), mad(xs)) else {
        return Vec::new();
    };
    let m = if m > 0.0 { m } else { f64::EPSILON };
    xs.iter()
        .map(|x| {
            let z = (x - med) / m;
            // Clamp so JSON never sees infinity (sign preserved).
            if z.is_finite() {
                z
            } else if z.is_sign_negative() {
                f64::MIN
            } else {
                f64::MAX
            }
        })
        .collect()
}

/// Indices of samples whose |modified Z-score| exceeds [`OUTLIER_THRESHOLD`].
pub fn outlier_indices(xs: &[f64]) -> Vec<usize> {
    modified_zscores(xs)
        .iter()
        .enumerate()
        .filter(|(_, z)| z.abs() > OUTLIER_THRESHOLD)
        .map(|(i, _)| i)
        .collect()
}

impl Stats {
    /// Summarize `xs`. Non-finite values are dropped first (indices then refer to the
    /// remaining values). Returns `None` when nothing finite is left.
    pub fn compute(xs: &[f64]) -> Option<Stats> {
        let v: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        let min = v.iter().copied().fold(f64::INFINITY, f64::min);
        let max = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Some(Stats {
            n: v.len(),
            mean: mean(&v)?,
            stddev: stddev(&v),
            median: median(&v)?,
            min,
            max,
            p95: if v.len() >= P95_MIN_SAMPLES {
                percentile_nearest_rank(&v, 95.0)
            } else {
                None
            },
            mad: mad(&v)?,
            outliers: outlier_indices(&v),
        })
    }

    /// Coefficient of variation `stddev / mean`, when both exist and mean ≠ 0.
    pub fn cv(&self) -> Option<f64> {
        let sd = self.stddev?;
        if self.mean == 0.0 {
            return None;
        }
        let cv = sd / self.mean.abs();
        cv.is_finite().then_some(cv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * b.abs().max(1.0)
    }

    #[test]
    fn empty_and_single() {
        assert_eq!(Stats::compute(&[]), None);
        assert_eq!(Stats::compute(&[f64::NAN, f64::INFINITY]), None);
        let s = Stats::compute(&[5.0]).unwrap();
        assert_eq!(
            (s.n, s.mean, s.median, s.min, s.max, s.mad),
            (1, 5.0, 5.0, 5.0, 5.0, 0.0)
        );
        assert_eq!(s.stddev, None);
        assert_eq!(s.p95, None);
        assert!(s.outliers.is_empty());
        assert_eq!(s.cv(), None);
    }

    #[test]
    fn known_dataset_classic() {
        // Classic textbook set: mean 5, population sd 2, sample sd sqrt(32/7).
        let xs = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        let s = Stats::compute(&xs).unwrap();
        assert_eq!(s.n, 8);
        assert!(close(s.mean, 5.0));
        assert!(close(s.stddev.unwrap(), (32.0f64 / 7.0).sqrt()));
        assert!(close(s.median, 4.5));
        assert_eq!((s.min, s.max), (2.0, 9.0));
        // |x - 4.5| = 2.5 .5 .5 .5 .5 .5 2.5 4.5 -> sorted .5 x5, 2.5, 2.5, 4.5 -> median .5
        assert!(close(s.mad, 0.5));
        assert_eq!(s.p95, None);
        // z(9) = 4.5/0.5 = 9 < 14.826 -> no outliers.
        assert!(s.outliers.is_empty());
    }

    #[test]
    fn median_odd_even_unsorted() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[f64::MAX, f64::MAX]), Some(f64::MAX));
    }

    #[test]
    fn p95_nearest_rank_only_from_20() {
        let xs19: Vec<f64> = (1..=19).map(f64::from).collect();
        assert_eq!(Stats::compute(&xs19).unwrap().p95, None);
        let xs20: Vec<f64> = (1..=20).map(f64::from).collect();
        // rank ceil(0.95*20) = 19 -> value 19.
        assert_eq!(Stats::compute(&xs20).unwrap().p95, Some(19.0));
        let xs100: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(Stats::compute(&xs100).unwrap().p95, Some(95.0));
        let xs21: Vec<f64> = (1..=21).map(f64::from).collect();
        // ceil(19.95) = 20.
        assert_eq!(Stats::compute(&xs21).unwrap().p95, Some(20.0));
        assert_eq!(percentile_nearest_rank(&[1.0], 0.0), None);
        assert_eq!(percentile_nearest_rank(&[1.0], 100.0), Some(1.0));
    }

    // The following cases are hyperfine's own outlier tests (src/outlier_detection.rs).
    #[test]
    fn hyperfine_outlier_cases() {
        let n = |xs: &[f64]| outlier_indices(xs).len();
        assert_eq!(0, n(&[]));
        assert_eq!(0, n(&[50.0]));
        assert_eq!(0, n(&[1000.0, 0.0]));
        assert_eq!(0, n(&[-0.2, 0.0, 0.2]));
        assert_eq!(1, n(&[-0.2, 0.0, 0.2, 4.0]));
        assert_eq!(1, n(&[0.5, 0.30, 0.29, 0.31, 0.30]));
        let normal = [
            2.33269488,
            1.42195907,
            -0.57527698,
            -0.31293437,
            2.2948158,
            0.75813273,
            -1.0712388,
            -0.96394741,
            -1.15897446,
            1.10976285,
        ];
        assert_eq!(0, n(&normal));
        let mut with2 = normal.to_vec();
        with2.extend([20.0, -500.0]);
        assert_eq!(outlier_indices(&with2), vec![10, 11]);
    }

    #[test]
    fn hyperfine_mad_zero_cases() {
        let xs = [10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 100.0];
        assert_eq!(outlier_indices(&xs), vec![7]);
        let xs = [10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 100.0, 100.0];
        assert_eq!(outlier_indices(&xs), vec![7, 8]);
        // All identical: MAD 0, every z is 0 -> no outliers, and z-scores stay finite.
        let same = [7.0; 12];
        assert!(outlier_indices(&same).is_empty());
        assert!(modified_zscores(&xs).iter().all(|z| z.is_finite()));
    }

    #[test]
    fn zero_mean_is_safe() {
        let s = Stats::compute(&[0.0, 0.0, 0.0]).unwrap();
        assert_eq!(s.mean, 0.0);
        assert_eq!(s.stddev, Some(0.0));
        assert_eq!(s.cv(), None);
        assert!(s.outliers.is_empty());
    }

    #[test]
    fn huge_values_do_not_overflow() {
        let s = Stats::compute(&[f64::MAX, f64::MAX, f64::MAX]).unwrap();
        assert!(s.mean.is_finite());
        assert_eq!(s.median, f64::MAX);
    }
}
