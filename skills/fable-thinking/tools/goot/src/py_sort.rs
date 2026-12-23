//! CPython's `list.sort`, ported.
//!
//! The scorer must reproduce the oracle's **exact bytes**, and the oracle
//! sorts with `results.sort(key=lambda r: r["score"], reverse=True)`.
//! That call is not a plain descending sort: CPython's comparator is
//! **one-way** ("is x < y"), so a `NaN` score ties with every other score,
//! and that tie relation is not transitive. Which of the tied rows comes
//! first is therefore decided by CPython's **algorithm**, not by its
//! comparator -- and a different algorithm breaks the ties differently.
//!
//! CPython 3.13's `list.sort` is Timsort:
//!
//! 1. `reverse=True` reverses the list, runs a **stable forward** sort, and
//!    reverses the result again.
//! 2. The forward sort finds natural runs (`count_run`), extends short runs
//!    with a binary insertion sort (`binarysort`) up to `minrun`, and merges
//!    them (`merge_at` -> `merge_lo` / `merge_hi`) with galloping. The merge
//!    order comes from `powerloop`.
//!
//! Ported from CPython 3.13.5 `Objects/listobject.c`.
//!
//! ⚠️ The plan this module implements claimed "NaN sorts last". That is
//! **false**, and it was withdrawn by measurement: the repo's own
//! `tests/golden/probe_sort_algorithm.py` fails 567 of 720 randomised
//! batches under that rule, and an exhaustive enumeration of every
//! permutation of `{NaN, 0, 1}` shows a NaN's final position depends on the
//! whole input order. This module reproduces CPython exactly instead.
//!
//! ⚠️ **Signed arithmetic.** CPython's offsets are `Py_ssize_t` (signed).
//! Two places go negative on purpose -- `lastofs = hint - ofs` in the
//! gallops, and `dest - (nb-1)` in `merge_hi` -- so this port uses `i64`
//! for those cursors rather than Rust's `usize`, which would panic on the
//! underflow.

/// The minimum number of consecutive wins before a merge starts galloping.
const MIN_GALLOP: usize = 7;
/// The longest run a binary insertion sort is asked to build.
const MAX_MINRUN: usize = 64;

/// Convert a signed offset back into an index.
///
/// The offsets CPython computes are non-negative wherever they are used to
/// address memory; the `debug_assert` makes a mistake here loud rather
/// than silent.
#[inline]
fn ix(offset: i64) -> usize {
    debug_assert!(offset >= 0, "negative index {}", offset);
    offset as usize
}

/// CPython's one-way comparison: "is `x` less than `y`".
///
/// A `NaN` is never less than anything, and nothing is less than a `NaN`,
/// so a `NaN` ties with every score.
#[inline]
fn islt(x: f64, y: f64) -> bool {
    x < y
}

/// CPython's `merge_compute_minrun`.
fn merge_compute_minrun(n: usize) -> usize {
    let mut n = n;
    let mut r = 0usize;
    while n >= MAX_MINRUN {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

/// CPython's `powerloop`: the merge-order exponent.
fn powerloop(s1: usize, n1: usize, n2: usize, n: usize) -> i32 {
    let mut result = 0i32;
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

/// CPython's `gallop_right`: the offset of the first element **greater**
/// than `key`, within `seq[base .. base + n)`.
///
/// `hint` is the offset of a known-good starting point.
fn gallop_right<T>(seq: &[(f64, T)], base: usize, key: f64, n: usize, hint: usize) -> usize {
    let n = n as i64;
    let hint = hint as i64;
    let mut lastofs: i64 = 0;
    let mut ofs: i64 = 1;
    if islt(key, seq[base + ix(hint)].0) {
        // key < seq[hint]: gallop left.
        let maxofs = hint + 1;
        while ofs < maxofs {
            if islt(key, seq[base + ix(hint - ofs)].0) {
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
        // seq[hint] <= key: gallop right.
        let maxofs = n - hint;
        while ofs < maxofs {
            if islt(key, seq[base + ix(hint + ofs)].0) {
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
        if islt(key, seq[base + ix(m)].0) {
            ofs = m;
        } else {
            lastofs = m + 1;
        }
    }
    ix(ofs)
}

/// CPython's `gallop_left`: the offset of the first element **greater than
/// or equal to** `key`, within `seq[base .. base + n)`.
fn gallop_left<T>(seq: &[(f64, T)], base: usize, key: f64, n: usize, hint: usize) -> usize {
    let n = n as i64;
    let hint = hint as i64;
    let mut lastofs: i64 = 0;
    let mut ofs: i64 = 1;
    if islt(seq[base + ix(hint)].0, key) {
        // seq[hint] < key: gallop right.
        let maxofs = n - hint;
        while ofs < maxofs {
            if islt(seq[base + ix(hint + ofs)].0, key) {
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
        // key <= seq[hint]: gallop left.
        let maxofs = hint + 1;
        while ofs < maxofs {
            if islt(seq[base + ix(hint - ofs)].0, key) {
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
        if islt(seq[base + ix(m)].0, key) {
            lastofs = m + 1;
        } else {
            ofs = m;
        }
    }
    ix(ofs)
}

/// Copy `data[ss .. se]` into `data[ds .. de]`.
///
/// The source range is cloned **before** anything is written, so an
/// overlapping range behaves like CPython's `memmove` -- which is what
/// `sortslice_memmove` does.
fn copy_range<T: Clone>(data: &mut Vec<(f64, T)>, ds: usize, de: usize, ss: usize, se: usize) {
    if ds >= de || ss >= se {
        return;
    }
    let source: Vec<(f64, T)> = data[ss..se].to_vec();
    data[ds..de].clone_from_slice(&source);
}

/// CPython's `binarysort`: a stable binary insertion sort.
///
/// `data[lo .. lo + ok]` is already sorted; this sorts up to `lo + n`.
fn binarysort<T: Clone>(data: &mut [(f64, T)], lo: usize, n: usize, ok: usize) {
    for i in ok..n {
        let pivot = data[lo + i].clone();
        let pivot_key = pivot.0;
        let mut left = 0usize;
        let mut right = i;
        while left < right {
            let mid = (left + right) >> 1;
            if islt(pivot_key, data[lo + mid].0) {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        // Slide the tail one slot to the right, then drop the pivot in.
        for m in (left + 1..=i).rev() {
            data[lo + m] = data[lo + m - 1].clone();
        }
        data[lo + left] = pivot;
    }
}

/// CPython's `count_run`: the length of the natural run at `lo`.
fn count_run<T: Clone>(data: &mut [(f64, T)], lo: usize, nremaining: usize) -> usize {
    let mut neq = 0usize;
    let mut n = 1usize;
    while n < nremaining {
        if islt(data[lo + n].0, data[lo + n - 1].0) {
            break;
        }
        n += 1;
    }
    if n == nremaining {
        return n;
    }
    if n > 1 {
        if islt(data[lo].0, data[lo + n - 1].0) {
            return n;
        }
        // The ascending run is all-equal: reverse it in place.
        data[lo..lo + n].reverse();
    }
    n += 1;
    while n < nremaining {
        if islt(data[lo + n].0, data[lo + n - 1].0) {
            // The most recent run of equal elements ends here.
            if neq > 0 {
                neq += 1;
                let start = lo + (n - neq);
                data[start..start + neq].reverse();
                neq = 0;
            }
        } else if islt(data[lo + n - 1].0, data[lo + n].0) {
            // The descending run is over.
            break;
        } else {
            neq += 1;
        }
        n += 1;
    }
    if neq > 0 {
        neq += 1;
        let start = lo + (n - neq);
        data[start..start + neq].reverse();
    }
    // Transform the descending run into an ascending one.
    data[lo..lo + n].reverse();
    // A naturally increasing suffix may extend the run.
    while n < nremaining {
        if islt(data[lo + n].0, data[lo + n - 1].0) {
            break;
        }
        n += 1;
    }
    n
}

/// CPython's `merge_lo`: merge two runs, filling from the front.
///
/// Run A is `data[base_a .. base_a + na]`, run B is `data[base_b ..
/// base_b + nb]`, and the two are adjacent.
fn merge_lo<T: Clone>(
    data: &mut Vec<(f64, T)>,
    base_a: usize,
    mut na: usize,
    base_b: usize,
    mut nb: usize,
    min_gallop_state: &mut usize,
) {
    let temp: Vec<(f64, T)> = data[base_a..base_a + na].to_vec();
    let mut dest = base_a;
    let mut ia = 0usize;
    let mut ib = base_b;
    // CPython reads the PERSISTENT value here (`ms->min_gallop`), so the
    // gallop threshold carries over from the previous merge.
    let mut min_gallop = *min_gallop_state;

    // CPython copies B's first element, then decrements nb.
    data[dest] = data[ib].clone();
    dest += 1;
    ib += 1;
    nb -= 1;
    if nb == 0 {
        data[dest..dest + na].clone_from_slice(&temp[ia..ia + na]);
        return;
    }
    if na == 1 {
        // The last element of A belongs at the end of the merge.
        copy_range(data, dest, dest + nb, ib, ib + nb);
        data[dest + nb] = temp[ia].clone();
        return;
    }

    loop {
        let mut acount = 0usize;
        let mut bcount = 0usize;
        // Straightforward merge until one run wins consistently.
        loop {
            if islt(data[ib].0, temp[ia].0) {
                data[dest] = data[ib].clone();
                dest += 1;
                ib += 1;
                bcount += 1;
                acount = 0;
                nb -= 1;
                if nb == 0 {
                    data[dest..dest + na].clone_from_slice(&temp[ia..ia + na]);
                    return;
                }
                if bcount >= min_gallop {
                    break;
                }
            } else {
                data[dest] = temp[ia].clone();
                dest += 1;
                ia += 1;
                acount += 1;
                bcount = 0;
                na -= 1;
                if na == 1 {
                    copy_range(data, dest, dest + nb, ib, ib + nb);
                    data[dest + nb] = temp[ia].clone();
                    return;
                }
                if acount >= min_gallop {
                    break;
                }
            }
        }
        // Galloping mode.
        min_gallop += 1;
        loop {
            if min_gallop > 1 {
                min_gallop -= 1;
            }
            *min_gallop_state = min_gallop;
            // Gallop right over run A, which lives in the temp buffer.
            let k = gallop_right(&temp, ia, data[ib].0, na, 0);
            acount = k;
            if k > 0 {
                data[dest..dest + k].clone_from_slice(&temp[ia..ia + k]);
                dest += k;
                ia += k;
                na -= k;
                if na == 1 {
                    copy_range(data, dest, dest + nb, ib, ib + nb);
                    data[dest + nb] = temp[ia].clone();
                    return;
                }
                if na == 0 {
                    return;
                }
            }
            data[dest] = data[ib].clone();
            dest += 1;
            ib += 1;
            nb -= 1;
            if nb == 0 {
                data[dest..dest + na].clone_from_slice(&temp[ia..ia + na]);
                return;
            }
            // Gallop left over run B, which lives in `data` at `ib`.
            let k = gallop_left(data, ib, temp[ia].0, nb, 0);
            bcount = k;
            if k > 0 {
                copy_range(data, dest, dest + k, ib, ib + k);
                dest += k;
                ib += k;
                nb -= k;
                if nb == 0 {
                    data[dest..dest + na].clone_from_slice(&temp[ia..ia + na]);
                    return;
                }
            }
            data[dest] = temp[ia].clone();
            dest += 1;
            ia += 1;
            na -= 1;
            if na == 1 {
                copy_range(data, dest, dest + nb, ib, ib + nb);
                data[dest + nb] = temp[ia].clone();
                return;
            }
            if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                break;
            }
        }
        min_gallop += 1;
        *min_gallop_state = min_gallop;
    }
}

/// CPython's `merge_hi`: merge two runs, filling from the back.
///
/// Run A is `data[base_a .. base_a + na]`, run B is `data[base_b ..
/// base_b + nb]`, and the two are adjacent.
///
/// The cursors are **signed**: CPython's `dest - (nb-1)` goes negative
/// when run A starts at index 0.
fn merge_hi<T: Clone>(
    data: &mut Vec<(f64, T)>,
    base_a: usize,
    mut na: usize,
    base_b: usize,
    mut nb: usize,
    min_gallop_state: &mut usize,
) {
    let temp: Vec<(f64, T)> = data[base_b..base_b + nb].to_vec();
    let mut dest = (base_b + nb - 1) as i64;
    let mut ia = (base_a + na - 1) as i64;
    let mut ib = (nb - 1) as i64;
    // CPython reads the PERSISTENT value here (`ms->min_gallop`).
    let mut min_gallop = *min_gallop_state;

    // CPython copies A's last element, then decrements na.
    data[ix(dest)] = data[ix(ia)].clone();
    dest -= 1;
    ia -= 1;
    na -= 1;
    if na == 0 {
        let de = ix(dest + 1);
        let ds = ix(dest - nb as i64 + 1);
        data[ds..de].clone_from_slice(&temp[0..nb]);
        return;
    }
    if nb == 1 {
        // The first element of B belongs at the front of the merge.
        let de = ix(dest + 1);
        let ds = ix(dest - na as i64 + 1);
        copy_range(data, ds, de, ix(ia - na as i64 + 1), ix(ia + 1));
        dest -= na as i64;
        data[ix(dest)] = temp[ix(ib)].clone();
        return;
    }

    loop {
        let mut acount = 0usize;
        let mut bcount = 0usize;
        loop {
            if islt(temp[ix(ib)].0, data[ix(ia)].0) {
                data[ix(dest)] = data[ix(ia)].clone();
                dest -= 1;
                ia -= 1;
                acount += 1;
                bcount = 0;
                na -= 1;
                if na == 0 {
                    let de = ix(dest + 1);
                    let ds = ix(dest - nb as i64 + 1);
                    data[ds..de].clone_from_slice(&temp[0..nb]);
                    return;
                }
                if acount >= min_gallop {
                    break;
                }
            } else {
                data[ix(dest)] = temp[ix(ib)].clone();
                dest -= 1;
                ib -= 1;
                bcount += 1;
                acount = 0;
                nb -= 1;
                if nb == 1 {
                    let de = ix(dest + 1);
                    let ds = ix(dest - na as i64 + 1);
                    copy_range(data, ds, de, ix(ia - na as i64 + 1), ix(ia + 1));
                    dest -= na as i64;
                    data[ix(dest)] = temp[ix(ib)].clone();
                    return;
                }
                if bcount >= min_gallop {
                    break;
                }
            }
        }
        min_gallop += 1;
        loop {
            if min_gallop > 1 {
                min_gallop -= 1;
            }
            *min_gallop_state = min_gallop;
            // Gallop right over run A, which lives in `data` at base_a.
            //
            // ⚠️ CPython INVERTS this one: `k = gallop_right(...); k = na - k;`
            // The gallop offset counts the A elements that are <= the
            // current B element, and `na - k` is the count that are
            // strictly greater -- those go to the BACK of the merge.
            let k = {
                let g = gallop_right(data, base_a, temp[ix(ib)].0, na, na - 1);
                na - g
            };
            acount = k;
            if k > 0 {
                let de = ix(dest + 1);
                let ds = ix(dest - k as i64 + 1);
                copy_range(data, ds, de, ix(ia - k as i64 + 1), ix(ia + 1));
                dest -= k as i64;
                ia -= k as i64;
                na -= k;
                if na == 0 {
                    let de = ix(dest + 1);
                    let ds = ix(dest - nb as i64 + 1);
                    data[ds..de].clone_from_slice(&temp[0..nb]);
                    return;
                }
            }
            data[ix(dest)] = temp[ix(ib)].clone();
            dest -= 1;
            ib -= 1;
            nb -= 1;
            if nb == 1 {
                let de = ix(dest + 1);
                let ds = ix(dest - na as i64 + 1);
                copy_range(data, ds, de, ix(ia - na as i64 + 1), ix(ia + 1));
                dest -= na as i64;
                data[ix(dest)] = temp[ix(ib)].clone();
                return;
            }
            // Gallop left over run B, which lives in the temp buffer.
            //
            // ⚠️ CPython INVERTS this one too: `k = gallop_left(...); k = nb - k;`
            let k = {
                let g = gallop_left(&temp, 0, data[ix(ia)].0, nb, nb - 1);
                nb - g
            };
            bcount = k;
            if k > 0 {
                let de = ix(dest + 1);
                let ds = ix(dest - k as i64 + 1);
                let ss = ix(ib - k as i64 + 1);
                let se = ix(ib + 1);
                data[ds..de].clone_from_slice(&temp[ss..se]);
                dest -= k as i64;
                ib -= k as i64;
                nb -= k;
                if nb == 1 {
                    let de = ix(dest + 1);
                    let ds = ix(dest - na as i64 + 1);
                    copy_range(data, ds, de, ix(ia - na as i64 + 1), ix(ia + 1));
                    dest -= na as i64;
                    data[ix(dest)] = temp[ix(ib)].clone();
                    return;
                }
                if nb == 0 {
                    let de = ix(dest + 1);
                    let ds = ix(dest - nb as i64 + 1);
                    data[ds..de].clone_from_slice(&temp[0..nb]);
                    return;
                }
            }
            data[ix(dest)] = data[ix(ia)].clone();
            dest -= 1;
            ia -= 1;
            na -= 1;
            if na == 0 {
                let de = ix(dest + 1);
                let ds = ix(dest - nb as i64 + 1);
                data[ds..de].clone_from_slice(&temp[0..nb]);
                return;
            }
            if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                break;
            }
        }
        min_gallop += 1;
        *min_gallop_state = min_gallop;
    }
}

/// CPython's `merge_at`: merge the pending runs at `i` and `i + 1`.
fn merge_at<T: Clone>(
    data: &mut Vec<(f64, T)>,
    pending: &mut [(usize, usize, i32)],
    count: &mut usize,
    i: usize,
    min_gallop_state: &mut usize,
) {
    let (base_a, na, power) = pending[i];
    let (base_b, nb, _) = pending[i + 1];
    pending[i] = (base_a, na + nb, power);
    if *count >= 3 && i == *count - 3 {
        pending[i + 1] = pending[i + 2];
    }
    *count -= 1;
    let mut base_a = base_a;
    let mut na = na;
    let mut nb = nb;
    let k = gallop_right(data, base_a, data[base_b].0, na, 0);
    base_a += k;
    na -= k;
    if na == 0 {
        return;
    }
    if nb == 0 {
        return;
    }
    nb = gallop_left(data, base_b, data[base_a + na - 1].0, nb, nb - 1);
    if nb == 0 {
        return;
    }
    if na <= nb {
        merge_lo(data, base_a, na, base_b, nb, min_gallop_state);
    } else {
        merge_hi(data, base_a, na, base_b, nb, min_gallop_state);
    }
}

/// CPython's forward (ascending) sort.
fn sort_forward<T: Clone>(data: &mut Vec<(f64, T)>) {
    let n = data.len();
    if n < 2 {
        return;
    }
    // CPython's `pending` is a fixed array indexed by the logical count
    // `ms->n` -- not a stack that shrinks. A merge decrements the count
    // but leaves the array alone, so a later run must be written at index
    // `count`, not appended to the end.
    let mut pending: Vec<(usize, usize, i32)> = vec![(0, 0, 0); n + 1];
    // CPython's `merge_init` sets `ms->min_gallop = MIN_GALLOP` ONCE per
    // sort; every merge then reads and updates it.
    let mut min_gallop_state = MIN_GALLOP;
    let mut count = 0usize;
    let mut base = 0usize;
    let mut nremaining = n;
    let minrun = merge_compute_minrun(nremaining);
    while nremaining > 0 {
        let mut runlen = count_run(data, base, nremaining);
        if runlen < minrun {
            let force = if nremaining > minrun { minrun } else { nremaining };
            binarysort(data, base, force, runlen);
            runlen = force;
        }
        // CPython's `found_new_run`.
        if count > 0 {
            let (s1, n1, _) = pending[count - 1];
            let power = powerloop(s1, n1, runlen, n);
            while count > 1 && pending[count - 2].2 > power {
                let idx = count - 2;
                merge_at(data, &mut pending, &mut count, idx, &mut min_gallop_state);
            }
            pending[count - 1].2 = power;
        }
        pending[count] = (base, runlen, 0);
        count += 1;
        base += runlen;
        nremaining -= runlen;
    }
    // CPython's `merge_force_collapse`.
    while count > 1 {
        let mut idx = count - 2;
        if idx > 0 && pending[idx - 1].1 < pending[idx + 1].1 {
            idx -= 1;
        }
        merge_at(data, &mut pending, &mut count, idx, &mut min_gallop_state);
    }
}

/// Sort `data` the way CPython's `list.sort(key=..., reverse=True)` does.
///
/// Each element carries its own sort key, so the key travels with the
/// payload exactly as CPython's `keys` array travels with its `values`.
pub fn sort_desc<T: Clone>(data: &mut Vec<(f64, T)>) {
    data.reverse();
    sort_forward(data);
    data.reverse();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain descending sort: the keys are unique and ordered.
    #[test]
    fn sorts_descending() {
        let mut data: Vec<(f64, usize)> = vec![(0.1, 0), (0.9, 1), (0.5, 2)];
        sort_desc(&mut data);
        assert_eq!(
            data.iter().map(|x| x.0).collect::<Vec<f64>>(),
            vec![0.9, 0.5, 0.1]
        );
    }

    /// Equal scores keep their input order: the sort is stable.
    #[test]
    fn is_stable_for_equal_scores() {
        let mut data: Vec<(f64, usize)> = vec![(0.5, 0), (0.5, 1), (0.5, 2)];
        sort_desc(&mut data);
        assert_eq!(
            data.iter().map(|x| x.1).collect::<Vec<usize>>(),
            vec![0, 1, 2]
        );
    }

    /// A NaN ties with every score, and its final position depends on the
    /// whole input order -- it is NOT simply "last".
    ///
    /// This is the measured CPython behaviour for this batch:
    /// 0.45, NaN, 0.41 comes back in that same order.
    #[test]
    fn a_nan_keeps_its_position_relative_to_its_neighbours() {
        let mut data: Vec<(f64, usize)> = vec![(0.45, 0), (f64::NAN, 1), (0.41, 2)];
        sort_desc(&mut data);
        assert_eq!(
            data.iter().map(|x| x.1).collect::<Vec<usize>>(),
            vec![0, 1, 2]
        );
    }

    /// A single row sorts to itself.
    #[test]
    fn one_element() {
        let mut data: Vec<(f64, usize)> = vec![(0.5, 0)];
        sort_desc(&mut data);
        assert_eq!(data[0].1, 0);
    }

    /// An empty batch is left alone.
    #[test]
    fn empty() {
        let mut data: Vec<(f64, usize)> = Vec::new();
        sort_desc(&mut data);
        assert!(data.is_empty());
    }

    /// A long batch exercises the merge machinery (n > minrun).
    #[test]
    fn a_long_batch_sorts_descending() {
        let mut data: Vec<(f64, usize)> = (0..200)
            .map(|i| (((i * 37) % 200) as f64 / 200.0, i))
            .collect();
        sort_desc(&mut data);
        for window in data.windows(2) {
            assert!(window[0].0 >= window[1].0, "not descending: {:?}", window);
        }
    }
}
