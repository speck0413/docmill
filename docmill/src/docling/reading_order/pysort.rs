//! CPython 3.13's `list.sort` (Objects/listobject.c), driven by a `<` predicate.
//!
//! Docling's reading order sorts with comparisons that are not total orders
//! (PageElement.__lt__, the heads comparator), where the result depends on the
//! exact sequence of comparisons, so the algorithm itself must be the same:
//! count_run, binary insertion up to minrun, powersort's merge policy, and
//! merge_lo/merge_hi with galloping.

const MIN_GALLOP: usize = 7;

/// Sort `v` in place exactly as CPython's `sorted(v)` would, `lt(a, b)` being `a < b`.
pub fn py_sort<T, F: FnMut(&T, &T) -> bool>(v: &mut Vec<T>, mut lt: F) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let items: Vec<T> = std::mem::take(v);
    let mut a: Vec<usize> = (0..n).collect();
    {
        let mut less = |x: usize, y: usize| lt(&items[x], &items[y]);
        let mut ms = MergeState { min_gallop: MIN_GALLOP, pending: Vec::new() };
        let minrun = compute_minrun(n);
        let mut lo = 0;
        let mut remaining = n;
        while remaining > 0 {
            let mut run = count_run(&mut a[lo..lo + remaining], &mut less);
            if run < minrun {
                let force = remaining.min(minrun);
                binarysort(&mut a[lo..lo + force], run, &mut less);
                run = force;
            }
            found_new_run(&mut ms, &mut a, run, &mut less);
            ms.pending.push((lo, run, 0));
            lo += run;
            remaining -= run;
        }
        merge_force_collapse(&mut ms, &mut a, &mut less);
    }
    let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
    *v = a.into_iter().map(|i| slots[i].take().unwrap()).collect();
}

fn compute_minrun(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

/// count_run (3.13): the longest non-descending run, or a descending run with
/// equal-element stretches kept stable, reversed into ascending order.
fn count_run<F: FnMut(usize, usize) -> bool>(lo: &mut [usize], lt: &mut F) -> usize {
    let nremaining = lo.len();
    let mut n = 1;
    while n < nremaining {
        if lt(lo[n], lo[n - 1]) {
            break;
        }
        n += 1;
    }
    if n == nremaining {
        return n;
    }
    if n > 1 {
        if lt(lo[0], lo[n - 1]) {
            return n;
        }
        lo[..n].reverse();
    }
    n += 1;
    let mut neq = 0usize;
    while n < nremaining {
        if lt(lo[n], lo[n - 1]) {
            if neq > 0 {
                let k = neq + 1;
                lo[n - k..n].reverse();
                neq = 0;
            }
        } else if lt(lo[n - 1], lo[n]) {
            break;
        } else {
            neq += 1;
        }
        n += 1;
    }
    if neq > 0 {
        let k = neq + 1;
        lo[n - k..n].reverse();
    }
    lo[..n].reverse();
    while n < nremaining {
        if lt(lo[n], lo[n - 1]) {
            break;
        }
        n += 1;
    }
    n
}

/// binarysort: a[..ok] is sorted; insert the rest by binary search.
fn binarysort<F: FnMut(usize, usize) -> bool>(a: &mut [usize], ok: usize, lt: &mut F) {
    let n = a.len();
    let mut ok = ok.max(1);
    while ok < n {
        let pivot = a[ok];
        let (mut l, mut r) = (0, ok);
        while l < r {
            let m = (l + r) >> 1;
            if lt(pivot, a[m]) {
                r = m;
            } else {
                l = m + 1;
            }
        }
        a.copy_within(l..ok, l + 1);
        a[l] = pivot;
        ok += 1;
    }
}

struct MergeState {
    min_gallop: usize,
    /// (start, len, power) per pending run.
    pending: Vec<(usize, usize, u32)>,
}

/// found_new_run (powersort): merge while the run below the top has a higher
/// power than the boundary between the top and the new run of length n2.
fn found_new_run<F: FnMut(usize, usize) -> bool>(ms: &mut MergeState, a: &mut [usize], n2: usize, lt: &mut F) {
    if let Some(&(s1, n1, _)) = ms.pending.last() {
        let power = powerloop(s1, n1, n2, a.len());
        while ms.pending.len() > 1 && ms.pending[ms.pending.len() - 2].2 > power {
            let i = ms.pending.len() - 2;
            merge_at(ms, a, i, lt);
        }
        ms.pending.last_mut().unwrap().2 = power;
    }
}

fn powerloop(s1: usize, n1: usize, n2: usize, n: usize) -> u32 {
    let mut result = 0u32;
    let mut a = 2 * s1 + n1;
    let mut b = a + n1 + n2;
    loop {
        result += 1;
        if a >= n {
            a -= n;
            b -= n;
        } else if b >= n {
            break;
        }
        a <<= 1;
        b <<= 1;
    }
    result
}

fn merge_force_collapse<F: FnMut(usize, usize) -> bool>(ms: &mut MergeState, a: &mut [usize], lt: &mut F) {
    while ms.pending.len() > 1 {
        let mut n = ms.pending.len() - 2;
        if n > 0 && ms.pending[n - 1].1 < ms.pending[n + 1].1 {
            n -= 1;
        }
        merge_at(ms, a, n, lt);
    }
}

fn merge_at<F: FnMut(usize, usize) -> bool>(ms: &mut MergeState, a: &mut [usize], i: usize, lt: &mut F) {
    let (sa, na, power) = ms.pending[i];
    let (sb, nb, _) = ms.pending[i + 1];
    ms.pending[i] = (sa, na + nb, power);
    ms.pending.remove(i + 1);
    let k = gallop_right(a[sb], &a[sa..sa + na], 0, lt);
    let sa = sa + k;
    let na = na - k;
    if na == 0 {
        return;
    }
    let key = a[sa + na - 1];
    let nb = gallop_left(key, &a[sb..sb + nb], nb - 1, lt);
    if nb == 0 {
        return;
    }
    if na <= nb {
        merge_lo(ms, a, sa, na, sb, nb, lt);
    } else {
        merge_hi(ms, a, sa, na, sb, nb, lt);
    }
}

/// gallop_left: the leftmost index where key belongs in sorted a (a[k-1] < key <= a[k]).
fn gallop_left<F: FnMut(usize, usize) -> bool>(key: usize, a: &[usize], hint: usize, lt: &mut F) -> usize {
    let n = a.len() as isize;
    let hint = hint as isize;
    let mut lastofs: isize = 0;
    let mut ofs: isize = 1;
    if lt(a[hint as usize], key) {
        let maxofs = n - hint;
        while ofs < maxofs {
            if lt(a[(hint + ofs) as usize], key) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        if ofs > maxofs {
            ofs = maxofs;
        }
        lastofs += hint;
        ofs += hint;
    } else {
        let maxofs = hint + 1;
        while ofs < maxofs {
            if lt(a[(hint - ofs) as usize], key) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        if ofs > maxofs {
            ofs = maxofs;
        }
        let k = lastofs;
        lastofs = hint - ofs;
        ofs = hint - k;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(a[m as usize], key) {
            lastofs = m + 1;
        } else {
            ofs = m;
        }
    }
    ofs as usize
}

/// gallop_right: the rightmost index where key belongs (a[k-1] <= key < a[k]).
fn gallop_right<F: FnMut(usize, usize) -> bool>(key: usize, a: &[usize], hint: usize, lt: &mut F) -> usize {
    let n = a.len() as isize;
    let hint = hint as isize;
    let mut lastofs: isize = 0;
    let mut ofs: isize = 1;
    if lt(key, a[hint as usize]) {
        let maxofs = hint + 1;
        while ofs < maxofs {
            if lt(key, a[(hint - ofs) as usize]) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        if ofs > maxofs {
            ofs = maxofs;
        }
        let k = lastofs;
        lastofs = hint - ofs;
        ofs = hint - k;
    } else {
        let maxofs = n - hint;
        while ofs < maxofs {
            if lt(key, a[(hint + ofs) as usize]) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        if ofs > maxofs {
            ofs = maxofs;
        }
        lastofs += hint;
        ofs += hint;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(key, a[m as usize]) {
            ofs = m;
        } else {
            lastofs = m + 1;
        }
    }
    ofs as usize
}

fn merge_lo<F: FnMut(usize, usize) -> bool>(
    ms: &mut MergeState,
    arr: &mut [usize],
    sa: usize,
    na: usize,
    sb: usize,
    nb: usize,
    lt: &mut F,
) {
    // ssa walks tmp (a copy of run a), ssb walks arr from sb, dest from sa.
    let tmp: Vec<usize> = arr[sa..sa + na].to_vec();
    let (mut pa, mut na) = (0usize, na);
    let (mut pb, mut nb) = (sb, nb);
    let mut dest = sa;
    arr[dest] = arr[pb];
    dest += 1;
    pb += 1;
    nb -= 1;
    let copy_b; // true: CopyB, false: Succeed
    'outer: {
        if nb == 0 {
            copy_b = false;
            break 'outer;
        }
        if na == 1 {
            copy_b = true;
            break 'outer;
        }
        let mut min_gallop = ms.min_gallop;
        loop {
            let mut acount = 0usize;
            let mut bcount = 0usize;
            loop {
                if lt(arr[pb], tmp[pa]) {
                    arr[dest] = arr[pb];
                    dest += 1;
                    pb += 1;
                    bcount += 1;
                    acount = 0;
                    nb -= 1;
                    if nb == 0 {
                        copy_b = false;
                        break 'outer;
                    }
                    if bcount >= min_gallop {
                        break;
                    }
                } else {
                    arr[dest] = tmp[pa];
                    dest += 1;
                    pa += 1;
                    acount += 1;
                    bcount = 0;
                    na -= 1;
                    if na == 1 {
                        copy_b = true;
                        break 'outer;
                    }
                    if acount >= min_gallop {
                        break;
                    }
                }
            }
            min_gallop += 1;
            loop {
                min_gallop -= (min_gallop > 1) as usize;
                ms.min_gallop = min_gallop;
                let k = gallop_right(arr[pb], &tmp[pa..pa + na], 0, lt);
                acount = k;
                if k > 0 {
                    arr[dest..dest + k].copy_from_slice(&tmp[pa..pa + k]);
                    dest += k;
                    pa += k;
                    na -= k;
                    if na == 1 {
                        copy_b = true;
                        break 'outer;
                    }
                    if na == 0 {
                        copy_b = false;
                        break 'outer;
                    }
                }
                arr[dest] = arr[pb];
                dest += 1;
                pb += 1;
                nb -= 1;
                if nb == 0 {
                    copy_b = false;
                    break 'outer;
                }
                let k = gallop_left(tmp[pa], &arr[pb..pb + nb], 0, lt);
                bcount = k;
                if k > 0 {
                    arr.copy_within(pb..pb + k, dest);
                    dest += k;
                    pb += k;
                    nb -= k;
                    if nb == 0 {
                        copy_b = false;
                        break 'outer;
                    }
                }
                arr[dest] = tmp[pa];
                dest += 1;
                pa += 1;
                na -= 1;
                if na == 1 {
                    copy_b = true;
                    break 'outer;
                }
                if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                    break;
                }
            }
            min_gallop += 1;
            ms.min_gallop = min_gallop;
        }
    }
    if copy_b {
        arr.copy_within(pb..pb + nb, dest);
        arr[dest + nb] = tmp[pa];
    } else if na > 0 {
        arr[dest..dest + na].copy_from_slice(&tmp[pa..pa + na]);
    }
}

fn merge_hi<F: FnMut(usize, usize) -> bool>(
    ms: &mut MergeState,
    arr: &mut [usize],
    sa: usize,
    na: usize,
    sb: usize,
    nb: usize,
    lt: &mut F,
) {
    // Pointers at the current element, walking down: ssa in arr, ssb in tmp.
    let tmp: Vec<usize> = arr[sb..sb + nb].to_vec();
    let (mut na, mut nb) = (na, nb);
    let mut dest = (sb + nb - 1) as isize;
    let mut pa = (sa + na - 1) as isize;
    let mut pb = (nb - 1) as isize;
    let u = |x: isize| x as usize;
    arr[u(dest)] = arr[u(pa)];
    dest -= 1;
    pa -= 1;
    na -= 1;
    let copy_a; // true: CopyA, false: Succeed
    'outer: {
        if na == 0 {
            copy_a = false;
            break 'outer;
        }
        if nb == 1 {
            copy_a = true;
            break 'outer;
        }
        let mut min_gallop = ms.min_gallop;
        loop {
            let mut acount = 0usize;
            let mut bcount = 0usize;
            loop {
                if lt(tmp[u(pb)], arr[u(pa)]) {
                    arr[u(dest)] = arr[u(pa)];
                    dest -= 1;
                    pa -= 1;
                    acount += 1;
                    bcount = 0;
                    na -= 1;
                    if na == 0 {
                        copy_a = false;
                        break 'outer;
                    }
                    if acount >= min_gallop {
                        break;
                    }
                } else {
                    arr[u(dest)] = tmp[u(pb)];
                    dest -= 1;
                    pb -= 1;
                    bcount += 1;
                    acount = 0;
                    nb -= 1;
                    if nb == 1 {
                        copy_a = true;
                        break 'outer;
                    }
                    if bcount >= min_gallop {
                        break;
                    }
                }
            }
            min_gallop += 1;
            loop {
                min_gallop -= (min_gallop > 1) as usize;
                ms.min_gallop = min_gallop;
                let k = gallop_right(tmp[u(pb)], &arr[sa..sa + na], na - 1, lt);
                let k = na - k;
                acount = k;
                if k > 0 {
                    dest -= k as isize;
                    pa -= k as isize;
                    arr.copy_within(u(pa + 1)..u(pa + 1) + k, u(dest + 1));
                    na -= k;
                    if na == 0 {
                        copy_a = false;
                        break 'outer;
                    }
                }
                arr[u(dest)] = tmp[u(pb)];
                dest -= 1;
                pb -= 1;
                nb -= 1;
                if nb == 1 {
                    copy_a = true;
                    break 'outer;
                }
                let k = gallop_left(arr[u(pa)], &tmp[..nb], nb - 1, lt);
                let k = nb - k;
                bcount = k;
                if k > 0 {
                    dest -= k as isize;
                    pb -= k as isize;
                    arr[u(dest + 1)..u(dest + 1) + k].copy_from_slice(&tmp[u(pb + 1)..u(pb + 1) + k]);
                    nb -= k;
                    if nb == 1 {
                        copy_a = true;
                        break 'outer;
                    }
                    if nb == 0 {
                        copy_a = false;
                        break 'outer;
                    }
                }
                arr[u(dest)] = arr[u(pa)];
                dest -= 1;
                pa -= 1;
                na -= 1;
                if na == 0 {
                    copy_a = false;
                    break 'outer;
                }
                if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                    break;
                }
            }
            min_gallop += 1;
            ms.min_gallop = min_gallop;
        }
    }
    if copy_a {
        // memmove(dest+1-na, ssa+1-na, na); dest -= na; *dest = *ssb
        let n = na as isize;
        arr.copy_within(u(pa + 1 - n)..u(pa + 1), u(dest + 1 - n));
        dest -= n;
        arr[u(dest)] = tmp[u(pb)];
    } else if nb > 0 {
        arr[u(dest - (nb as isize - 1))..u(dest + 1)].copy_from_slice(&tmp[..nb]);
    }
}

#[cfg(test)]
mod tests {
    /// Compares with CPython on random non-transitive comparators. The fixture
    /// comes from scratchpad tooling: lines "n seed" + permutation; set
    /// PYSORT_FIXTURE to run.
    #[test]
    fn matches_cpython() {
        let Ok(path) = std::env::var("PYSORT_FIXTURE") else { return };
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines = text.lines();
        let mut cases = 0;
        while let Some(head) = lines.next() {
            let mut it = head.split_whitespace().map(|x| x.parse::<u64>().unwrap());
            let (n, seed) = (it.next().unwrap() as usize, it.next().unwrap());
            let want: Vec<usize> = lines.next().unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
            let mut v: Vec<usize> = (0..n).collect();
            super::py_sort(&mut v, |&a, &b| lt_hash(seed, a, b));
            assert_eq!(v, want, "n={n} seed={seed}");
            cases += 1;
        }
        eprintln!("{cases} cases match");
    }

    /// Mostly ordered (a < b by value) with seeded random flips, so runs and galloping occur.
    pub fn lt_hash(seed: u64, a: usize, b: usize) -> bool {
        let mut x = seed ^ ((a as u64) << 32) ^ (b as u64).wrapping_mul(0x9E3779B97F4A7C15);
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^= x >> 33;
        x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
        x ^= x >> 33;
        let v = |i: usize| ((i as u64).wrapping_mul(2654435761) % 1000) as i64 / 10;
        if x % 10 == 0 { x % 20 == 0 } else { v(a) < v(b) }
    }
}
