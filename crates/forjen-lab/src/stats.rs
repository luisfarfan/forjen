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

/// The value below which a share of the sorted values lies (`0.5`: the median), the nearest rank.
pub fn quantile(sorted: &[f64], share: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

/// What the rank-sum test says of two samples: its two-sided p, and which way `b` lies from `a`
/// (negative: `b` tends lower; positive: higher; zero: neither). The direction is the test's own, so tied
/// medians do not hide a shift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankSum {
    pub p: f64,
    pub shift: f64,
}

/// The rank-sum test (Mann-Whitney) of two independent samples: the normal approximation with the
/// correction for ties and for continuity. Fit for ten values a side and more.
pub fn rank_sum(a: &[f64], b: &[f64]) -> RankSum {
    let (n1, n2) = (a.len() as f64, b.len() as f64);
    if a.is_empty() || b.is_empty() {
        return RankSum { p: 1.0, shift: 0.0 };
    }
    let mut all: Vec<(f64, bool)> = a.iter().map(|v| (*v, true)).chain(b.iter().map(|v| (*v, false))).collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut rank_a, mut ties, mut i) = (0.0, 0.0, 0);
    while i < all.len() {
        let j = (i..all.len()).find(|&j| all[j].0 != all[i].0).unwrap_or(all.len());
        let (count, mid) = ((j - i) as f64, (i + j + 1) as f64 / 2.0);
        rank_a += mid * all[i..j].iter().filter(|(_, first)| *first).count() as f64;
        ties += count.powi(3) - count;
        i = j;
    }
    let u = rank_a - n1 * (n1 + 1.0) / 2.0;
    // `a` ranking above its expectation means `b` lies lower.
    let shift = n1 * n2 / 2.0 - u;
    let n = n1 + n2;
    let variance = n1 * n2 / 12.0 * ((n + 1.0) - ties / (n * (n - 1.0)));
    if variance <= 0.0 {
        return RankSum { p: 1.0, shift: 0.0 };
    }
    let z = (shift.abs() - 0.5).max(0.0) / variance.sqrt();
    RankSum { p: (2.0 * (1.0 - normal_cdf(z))).clamp(0.0, 1.0), shift }
}

/// The standard normal distribution below `z` (Abramowitz and Stegun 7.1.26: error under 1.5e-7).
fn normal_cdf(z: f64) -> f64 {
    let x = z / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let erf = 1.0 - poly * (-x * x).exp();
    0.5 * (1.0 + if x >= 0.0 { erf } else { -erf })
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

/// The natural logarithm of `n choose k`, for exact tests on counts too large for `choose`.
fn ln_choose(n: u64, k: u64) -> f64 {
    (0..k.min(n - k)).map(|i| ((n - i) as f64 / (i + 1) as f64).ln()).sum()
}

/// Fisher's exact test, two-sided, on a two-by-two table: `a` and `b` are one side's two outcomes, `c`
/// and `d` the other's. The p is the probability, with the margins fixed, of a table as unlikely as this
/// one or less.
pub fn fisher(a: u64, b: u64, c: u64, d: u64) -> f64 {
    let (row, col, n) = (a + b, a + c, a + b + c + d);
    if row == 0 || row == n || col == 0 || col == n {
        return 1.0;
    }
    let ln_p = |x: u64| ln_choose(row, x) + ln_choose(n - row, col - x) - ln_choose(n, col);
    let seen = ln_p(a);
    let low = col.saturating_sub(n - row);
    let p: f64 = (low..=row.min(col)).map(ln_p).filter(|l| *l <= seen + 1e-7).map(f64::exp).sum();
    p.min(1.0)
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
    fn fishers_test_gives_the_known_values() {
        // The lady tasting tea: 3 and 1 against 1 and 3, p = 0.4857.
        assert!((fisher(3, 1, 1, 3) - 0.485_714).abs() < 1e-5, "{}", fisher(3, 1, 1, 3));
        // 1 and 9 against 11 and 3: p = 0.002759 (R's fisher.test).
        assert!((fisher(1, 9, 11, 3) - 0.002_759).abs() < 1e-5, "{}", fisher(1, 9, 11, 3));
        assert_eq!(fisher(10, 0, 10, 0), 1.0, "nobody failed: nothing to tell");
        assert!(fisher(900, 100, 900, 100) > 0.99 && fisher(990, 10, 900, 100) < 1e-10, "large counts stay finite");
    }

    #[test]
    fn the_rank_sum_test_tells_a_shift_from_chance() {
        let a: Vec<f64> = (0..20).map(|i| 100.0 + f64::from(i)).collect();
        let shifted: Vec<f64> = a.iter().map(|v| v + 30.0).collect();
        let up = rank_sum(&a, &shifted);
        assert!(up.p < 0.001 && up.shift > 0.0, "{up:?}");
        let mixed: Vec<f64> = a.iter().map(|v| v + if *v as i64 % 2 == 0 { 1.0 } else { -1.0 }).collect();
        assert!(rank_sum(&a, &mixed).p > 0.5);
        assert_eq!(rank_sum(&[5.0; 12], &[5.0; 12]).p, 1.0, "all tied: nothing to tell");
        assert_eq!(rank_sum(&[], &a).p, 1.0);
        // Known value: two samples of ten, no overlap, p about 0.00018 (normal approximation).
        let low: Vec<f64> = (0..10).map(f64::from).collect();
        let high: Vec<f64> = (10..20).map(f64::from).collect();
        assert!((rank_sum(&low, &high).p - 0.000_18).abs() < 0.000_05);
        // Tied medians, a real shift: twelve zeros and eight fives against twenty zeros.
        let base: Vec<f64> = [0.0; 12].into_iter().chain([5.0; 8]).collect();
        let down = rank_sum(&base, &[0.0; 20]);
        assert!(down.p < 0.01 && down.shift < 0.0, "the candidate lies lower: {down:?}");
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0, 5.0], 0.5), 3.0);
    }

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
