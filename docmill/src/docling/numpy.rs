//! numpy's float64 reductions, bit for bit: np.sum (pairwise summation with an
//! 8-way unrolled base case of up to 128 items), np.mean, np.nanmean and
//! np.nanquantile with the default linear method.

/// np.sum of a float64 array (pairwise_sum_DOUBLE).
pub fn sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut r = 0.0;
        for &x in a {
            r += x;
        }
        return r;
    }
    if n <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        return res;
    }
    let mut n2 = n / 2;
    n2 -= n2 % 8;
    sum(&a[..n2]) + sum(&a[n2..])
}

/// np.mean; NaN for an empty array.
pub fn mean(a: &[f64]) -> f64 {
    sum(a) / a.len() as f64
}

/// np.nanmean: NaNs count as zero in the sum and not in the count; NaN if all are NaN.
pub fn nanmean(a: &[f64]) -> f64 {
    let replaced: Vec<f64> = a.iter().map(|&x| if x.is_nan() { 0.0 } else { x }).collect();
    let count = a.iter().filter(|x| !x.is_nan()).count();
    sum(&replaced) / count as f64
}

/// np.nanquantile(a, q) with method="linear"; NaN if all are NaN.
pub fn nanquantile(a: &[f64], q: f64) -> f64 {
    let mut v: Vec<f64> = a.iter().copied().filter(|x| !x.is_nan()).collect();
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let n = v.len();
    let vi = (n as f64 - 1.0) * q;
    if vi >= n as f64 - 1.0 {
        return v[n - 1];
    }
    if vi < 0.0 {
        return v[0];
    }
    let prev = vi.floor();
    let gamma = vi - prev;
    let (lo, hi) = (v[prev as usize], v[prev as usize + 1]);
    let diff = hi - lo;
    if gamma >= 0.5 { hi - diff * (1.0 - gamma) } else { lo + diff * gamma }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quantile_and_means() {
        assert_eq!(super::nanquantile(&[1.0, f64::NAN, 0.0, 1.0], 0.1), 0.2);
        assert_eq!(super::nanmean(&[1.0, f64::NAN, 0.5]), 0.75);
        assert!(super::nanmean(&[f64::NAN]).is_nan());
        let a: Vec<f64> = (0..300).map(|i| (i as f64 * 0.37).sin()).collect();
        assert_eq!(super::sum(&a), super::sum(&a[..144]) + super::sum(&a[144..]));
    }
}
