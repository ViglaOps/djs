//! One small stable sort (0043): `core`'s slice sorts are fast but monomorphize several
//! kilobytes of wasm per element type (small-sort networks, pivot selection), and none of
//! djs's sorts is hot enough to pay for that.

use alloc::vec;
use alloc::vec::Vec;

use crate::heap::HeapError;

/// Sorts `v` stably by `less`: a bottom-up merge sort of indexes, then one permutation.
/// (Its own loop, not [`try_sort_by`]'s: the step's countdown in every instantiation
/// cost wasm size.)
pub(crate) fn sort_by<T>(v: &mut Vec<T>, mut less: impl FnMut(&T, &T) -> bool) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let mut idx: Vec<u32> = (0..n as u32).collect();
    let mut tmp: Vec<u32> = vec![0; n];
    let mut width = 1;
    while width < n {
        let mut i = 0;
        while i < n {
            let mid = (i + width).min(n);
            let end = (i + 2 * width).min(n);
            let (mut a, mut b) = (i, mid);
            for slot in &mut tmp[i..end] {
                // Take from the right run only when strictly less: stable.
                let right = b < end && (a >= mid || less(&v[idx[b] as usize], &v[idx[a] as usize]));
                if right {
                    *slot = idx[b];
                    b += 1;
                } else {
                    *slot = idx[a];
                    a += 1;
                }
            }
            i = end;
        }
        core::mem::swap(&mut idx, &mut tmp);
        width *= 2;
    }
    let mut items: Vec<Option<T>> = v.drain(..).map(Some).collect();
    v.extend(
        idx.iter()
            .map(|&i| items[i as usize].take().expect("a permutation")),
    );
}

/// The elements a merge places between two calls of [`try_sort_indexes`]'s `step`.
pub(crate) const STEP: u32 = 1024;

/// The stable order of `n` elements by `less` (of their indexes), as [`sort_by`] sorts:
/// `order[k]` is the index of the element that goes to `k`. Calls `step(k)` before it
/// places the next `k` elements ([`STEP`] at a time, `n` per pass of the merge in all)
/// and stops with its error: a sort that pays its fuel as it goes (0319). One copy for
/// every caller (`dyn`): wasm size.
pub(crate) fn try_sort_indexes(
    n: usize,
    less: &mut dyn FnMut(u32, u32) -> bool,
    step: &mut dyn FnMut(u32) -> Result<(), HeapError>,
) -> Result<Vec<u32>, HeapError> {
    let mut idx: Vec<u32> = (0..n as u32).collect();
    if n < 2 {
        return Ok(idx);
    }
    let mut tmp: Vec<u32> = vec![0; n];
    let mut width = 1;
    while width < n {
        let mut i = 0;
        // Elements left to place before the next `step`.
        let mut due = 0;
        while i < n {
            let mid = (i + width).min(n);
            let end = (i + 2 * width).min(n);
            let (mut a, mut b) = (i, mid);
            for (k, slot) in tmp[i..end].iter_mut().enumerate() {
                if due == 0 {
                    due = STEP.min((n - i - k) as u32);
                    step(due)?;
                }
                due -= 1;
                // Take from the right run only when strictly less: stable.
                let right = b < end && (a >= mid || less(idx[b], idx[a]));
                if right {
                    *slot = idx[b];
                    b += 1;
                } else {
                    *slot = idx[a];
                    a += 1;
                }
            }
            i = end;
        }
        core::mem::swap(&mut idx, &mut tmp);
        width *= 2;
    }
    Ok(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_stably() {
        for n in 0..70u32 {
            let mut v: Vec<(u32, u32)> = (0..n).map(|i| ((i * 7919) % 13, i)).collect();
            let mut want = v.clone();
            want.sort_by_key(|e| e.0);
            sort_by(&mut v, |a, b| a.0 < b.0);
            assert_eq!(v, want);
        }
    }

    #[test]
    fn steps_count_every_placement() {
        for n in [0u32, 1, 2, 3, 1023, 1024, 1025, 5000] {
            let v: Vec<u32> = (0..n).map(|i| (i * 7919) % 1009).collect();
            let mut placed = 0u64;
            let order = try_sort_indexes(
                n as usize,
                &mut |a, b| v[a as usize] < v[b as usize],
                &mut |k| {
                    placed += u64::from(k);
                    Ok(())
                },
            )
            .unwrap();
            let passes = if n < 2 {
                0
            } else {
                32 - (n - 1).leading_zeros()
            };
            assert_eq!(placed, u64::from(n) * u64::from(passes), "n {n}");
            let mut want = v.clone();
            sort_by(&mut want, |a, b| a < b);
            let got: Vec<u32> = order.iter().map(|&i| v[i as usize]).collect();
            assert_eq!(got, want, "n {n}");
            let mut calls = 0;
            let r = try_sort_indexes(
                n as usize,
                &mut |a, b| v[a as usize] < v[b as usize],
                &mut |_| {
                    calls += 1;
                    if calls > 2 {
                        Err(HeapError::OutOfFuel)
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(r.is_err(), placed > 2 * u64::from(STEP), "n {n}");
        }
    }
}
