//! Paired comparisons of a baseline and a candidate over the same cases, without a library and with the
//! same answer every time (the resampling has a fixed seed). Descriptive: no correction for many
//! comparisons is made, and a report says so.

/// A small generator with a fixed seed: resampling that gives the same interval on every machine.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() { 0.0 } else { values.iter().sum::<f64>() / values.len() as f64 }
}

/// The 95% percentile bootstrap interval of the mean: `resamples` draws with replacement.
pub fn bootstrap(values: &[f64], resamples: usize, seed: u64) -> (f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let mut rng = XorShift(seed.max(1));
    let mut means: Vec<f64> = (0..resamples).map(|_| mean(&(0..values.len()).map(|_| values[rng.below(values.len())]).collect::<Vec<_>>())).collect();
    means.sort_by(f64::total_cmp);
    let at = |q: f64| means[((q * (resamples as f64 - 1.0)).round() as usize).min(resamples - 1)];
    (at(0.025), at(0.975))
}

/// `n choose k` as a float, for the exact tests.
fn choose(n: u64, k: u64) -> f64 {
    (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

/// The two-sided exact sign test over paired differences: ties are left out.
pub fn sign_test(better: u64, worse: u64) -> f64 {
    let m = better + worse;
    if m == 0 {
        return 1.0;
    }
    let tail: f64 = (0..=better.min(worse)).map(|i| choose(m, i)).sum::<f64>() / 2f64.powi(m as i32);
    (2.0 * tail).min(1.0)
}

/// McNemar's exact test on paired pass/fail: `b` passed only with the baseline, `c` only with the candidate.
pub fn mcnemar(b: u64, c: u64) -> f64 {
    sign_test(c, b)
}

/// A paired comparison: each case scored with the baseline and with the candidate.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Paired {
    pub cases: usize,
    pub baseline: f64,
    pub candidate: f64,
    /// The mean difference and its 95% bootstrap interval.
    pub delta: f64,
    pub interval: (f64, f64),
    pub better: u64,
    pub worse: u64,
    pub sign_p: f64,
}

pub fn paired(baseline: &[f64], candidate: &[f64]) -> Paired {
    let deltas: Vec<f64> = baseline.iter().zip(candidate).map(|(b, c)| c - b).collect();
    let better = deltas.iter().filter(|d| **d > 0.0).count() as u64;
    let worse = deltas.iter().filter(|d| **d < 0.0).count() as u64;
    Paired {
        cases: deltas.len(),
        baseline: mean(baseline),
        candidate: mean(candidate),
        delta: mean(&deltas),
        interval: bootstrap(&deltas, 4000, 7),
        better,
        worse,
        sign_p: sign_test(better, worse),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_test_matches_its_table() {
        assert_eq!(sign_test(0, 0), 1.0);
        assert!((sign_test(5, 0) - 0.0625).abs() < 1e-12, "2 × 1/32");
        assert!((sign_test(8, 2) - 0.109375).abs() < 1e-12, "2 × 56/1024");
        assert_eq!(sign_test(3, 3), 1.0);
        assert_eq!(mcnemar(0, 6), sign_test(6, 0));
    }

    #[test]
    fn the_interval_is_the_same_every_time_and_holds_the_mean() {
        let values = [0.0, 1.0, 1.0, 0.5, 1.0, 0.0, 1.0, 1.0];
        let (lo, hi) = bootstrap(&values, 4000, 7);
        assert_eq!(bootstrap(&values, 4000, 7), (lo, hi));
        assert!(lo <= mean(&values) && mean(&values) <= hi && lo < hi);
    }

    #[test]
    fn a_paired_comparison_counts_both_ways() {
        let result = paired(&[1.0, 0.0, 0.0, 1.0], &[1.0, 1.0, 1.0, 0.0]);
        assert_eq!((result.better, result.worse, result.cases), (2, 1, 4));
        assert!((result.delta - 0.25).abs() < 1e-12);
    }
}
