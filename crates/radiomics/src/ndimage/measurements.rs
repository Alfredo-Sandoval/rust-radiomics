//! Connected components and object extents: `label` and `find_objects`.
//!
//! `label` numbers the components of the nonzero voxels in the C order of their first
//! voxel, as `scipy.ndimage.label` does. The array is cut into slabs along its first axis
//! that rayon workers label independently; a union-find over the slab boundaries then
//! joins components that cross them.

use crate::ndimage::morphology::{Grid, Truthy};
use crate::{Error, Result};
use ndarray::{ArrayD, ArrayViewD, Axis, IxDyn};
use rayon::prelude::*;
use std::ops::Range;

/// The root of `id` in the union-find `parent`, compressing the path.
fn find(parent: &mut [u32], mut id: u32) -> u32 {
    while parent[id as usize] != id {
        let up = parent[parent[id as usize] as usize];
        parent[id as usize] = up;
        id = up;
    }
    id
}

/// Join the sets of `a` and `b`; the smaller root becomes the root of both.
fn union(parent: &mut [u32], a: u32, b: u32) -> u32 {
    let (a, b) = (find(parent, a), find(parent, b));
    let root = a.min(b);
    parent[a as usize] = root;
    parent[b as usize] = root;
    root
}

/// The runs of nonzero bytes in `row` as `start..end`.
fn runs(row: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut x = 0;
    std::iter::from_fn(move || {
        while x < row.len() && row[x] == 0 {
            x += 1;
        }
        if x == row.len() {
            return None;
        }
        let start = x;
        while x < row.len() && row[x] != 0 {
            x += 1;
        }
        Some(start..x)
    })
}

/// Label the rows `rows` of one slab, whose labels `out` start at the slab's first row.
/// Labels are provisional ids numbered from 1 in C order; the returned union-find joins
/// the ids of one component within the slab.
fn label_slab(grid: &Grid, src: &[u8], out: &mut [i32], rows: Range<usize>) -> Vec<u32> {
    let len = grid.len;
    let mut parent = vec![0u32];
    let mut coords = vec![0usize; grid.lead.len()];
    let mut near: Vec<(usize, usize)> = Vec::new();
    for r in rows.clone() {
        grid.coords(r, &mut coords);
        near.clear();
        for offset in grid.offsets.iter().filter(|o| o.earlier) {
            if let Some(n) = grid.neighbor(r, &coords, offset)
                && n >= rows.start
            {
                near.push(((n - rows.start) * len, usize::from(offset.wide)));
            }
        }
        let (before, rest) = out.split_at_mut((r - rows.start) * len);
        let row = &mut rest[..len];
        for run in runs(&src[r * len..][..len]) {
            let mut id = 0u32;
            for &(base, reach) in &near {
                let lo = run.start.saturating_sub(reach);
                let hi = (run.end + reach).min(len);
                let mut last = 0;
                for &l in &before[base + lo..base + hi] {
                    if l != 0 && l != last {
                        last = l;
                        id = if id == 0 {
                            l as u32
                        } else {
                            union(&mut parent, id, l as u32)
                        };
                    }
                }
            }
            if id == 0 {
                id = parent.len() as u32;
                parent.push(id);
            }
            row[run].fill(id as i32);
        }
    }
    parent
}

/// Label the connected components of the nonzero voxels of `input` and count them.
///
/// `connectivity` is the connectivity of `generate_binary_structure(ndim, connectivity)`:
/// 1 joins voxels sharing a face and `ndim` joins voxels sharing a corner. Labels are `i32`.
pub fn label<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
) -> Result<(ArrayD<i32>, usize)> {
    let grid = Grid::new(input.shape(), connectivity)?;
    if input.len() >= i32::MAX as usize - 1 {
        return Err(Error::InvalidInput(
            "input is too large for 32-bit labels".into(),
        ));
    }
    let shape = input.shape();
    if input.is_empty() {
        return Ok((ArrayD::zeros(IxDyn(shape)), 0));
    }
    let src = T::bytes(input);
    let len = grid.len;
    let (planes, plane_rows) = if shape.len() == 1 {
        (1, 1)
    } else {
        (shape[0], grid.rows / shape[0])
    };
    let slabs = planes
        .min(rayon::current_num_threads() * 2)
        .min(src.len().div_ceil(1 << 15))
        .max(1);
    let slab_planes = planes.div_ceil(slabs);
    let slab_len = slab_planes * plane_rows * len;
    let mut out = vec![0i32; src.len()];
    let parents: Vec<Vec<u32>> = out
        .par_chunks_mut(slab_len)
        .enumerate()
        .map(|(k, chunk)| {
            let first = k * slab_planes * plane_rows;
            label_slab(&grid, &src, chunk, first..first + chunk.len() / len)
        })
        .collect();
    // Provisional ids of slab k are offset[k] + 1.. in the joined numbering.
    let mut offset = Vec::with_capacity(parents.len());
    let mut total = 0usize;
    for parent in &parents {
        offset.push(total);
        total += parent.len() - 1;
    }
    let mut parent = vec![0u32; total + 1];
    for (k, local) in parents.iter().enumerate() {
        for (i, &p) in local.iter().enumerate().skip(1) {
            parent[offset[k] + i] = (offset[k] + p as usize) as u32;
        }
    }
    drop(parents);
    // Join components across the boundary between slab k - 1 and slab k.
    let mut coords = vec![0usize; grid.lead.len()];
    for k in 1..offset.len() {
        let first = k * slab_planes * plane_rows;
        for r in first..first + plane_rows {
            grid.coords(r, &mut coords);
            for run in runs(&src[r * len..][..len]) {
                let mut id = (offset[k] as i32 + out[r * len + run.start]) as u32;
                for o in grid.offsets.iter().filter(|o| o.earlier) {
                    let Some(n) = grid.neighbor(r, &coords, o) else {
                        continue;
                    };
                    if n >= first {
                        continue;
                    }
                    let reach = usize::from(o.wide);
                    let lo = run.start.saturating_sub(reach);
                    let hi = (run.end + reach).min(len);
                    let mut last = 0;
                    for &l in &out[n * len + lo..n * len + hi] {
                        if l != 0 && l != last {
                            last = l;
                            id = union(&mut parent, id, (offset[k - 1] as i32 + l) as u32);
                        }
                    }
                }
            }
        }
    }
    // Number the roots in increasing id, which is the C order of their first voxels.
    let mut number = vec![0u32; total + 1];
    let mut count = 0u32;
    for id in 1..=total as u32 {
        let root = find(&mut parent, id);
        if root == id {
            count += 1;
            number[id as usize] = count;
        } else {
            number[id as usize] = number[root as usize];
        }
    }
    out.par_chunks_mut(slab_len)
        .enumerate()
        .for_each(|(k, chunk)| {
            for v in chunk.iter_mut().filter(|v| **v != 0) {
                *v = number[offset[k] + *v as usize] as i32;
            }
        });
    let labels = ArrayD::from_shape_vec(IxDyn(shape), out).expect("input shape");
    Ok((labels, count as usize))
}

/// Integer element types of a label array.
pub trait LabelValue: Copy + Ord + Send + Sync + 'static {
    /// `value - 1` when it lies in `0..max_label`, else `usize::MAX`.
    fn index(self, max_label: usize) -> usize;
    /// The value as a signed integer wide enough for every label type.
    fn widen(self) -> i128;
}

macro_rules! label_value {
    ($($type:ty),*) => {$(
        impl LabelValue for $type {
            #[inline(always)]
            fn index(self, max_label: usize) -> usize {
                let i = (self as i64).wrapping_sub(1) as u64;
                if i < max_label as u64 { i as usize } else { usize::MAX }
            }
            fn widen(self) -> i128 {
                self as i128
            }
        }
    )*};
}
label_value!(u8, i8, u16, i16, u32, i32, i64);

impl LabelValue for u64 {
    #[inline(always)]
    fn index(self, max_label: usize) -> usize {
        let i = self.wrapping_sub(1);
        if i < max_label as u64 {
            i as usize
        } else {
            usize::MAX
        }
    }
    fn widen(self) -> i128 {
        self as i128
    }
}

/// The largest value of a nonempty label array.
pub fn max_label<T: LabelValue>(input: &ArrayViewD<'_, T>) -> Result<i128> {
    let largest = if input.ndim() == 1 {
        input.iter().copied().max()
    } else {
        (0..input.shape()[0])
            .into_par_iter()
            .filter_map(|p| input.index_axis(Axis(0), p).iter().copied().max())
            .max()
    };
    largest
        .map(LabelValue::widen)
        .ok_or_else(|| Error::InvalidInput("input must not be empty".into()))
}

/// Per-axis bounds of the voxels of each label, `None` for an absent label.
struct Bounds {
    lower: Vec<usize>,
    upper: Vec<usize>,
    seen: Vec<u64>,
}

/// `scipy.ndimage.find_objects` for the labels `1..=max_label`: the minimal box of each
/// label as one `start..stop` range per axis, or `None` where the label is absent.
/// Voxels with other values are ignored. The input may have any strides.
pub fn find_objects<T: LabelValue>(
    input: &ArrayViewD<'_, T>,
    max_label: usize,
) -> Result<Vec<Option<Vec<Range<usize>>>>> {
    let nd = input.ndim();
    if nd == 0 {
        return Err(Error::InvalidInput(
            "input must have at least one dimension".into(),
        ));
    }
    let table = max_label
        .checked_mul(nd)
        .filter(|&n| n < (1 << 40))
        .ok_or_else(|| Error::InvalidInput("max_label is too large".into()))?;
    let scan = |planes: Range<usize>| -> Bounds {
        let mut b = Bounds {
            lower: vec![usize::MAX; table],
            upper: vec![0; table],
            seen: vec![0; max_label],
        };
        let mut stamp = 0u64;
        let mut coords = vec![0usize; nd];
        let mut lane_scan = |lane: ndarray::ArrayView1<'_, T>, coords: &[usize]| {
            stamp += 1;
            let mut flush = |i: usize, start: usize, end: usize| {
                let at = i * nd;
                if b.seen[i] != stamp {
                    b.seen[i] = stamp;
                    for axis in 0..nd - 1 {
                        b.lower[at + axis] = b.lower[at + axis].min(coords[axis]);
                        b.upper[at + axis] = b.upper[at + axis].max(coords[axis] + 1);
                    }
                    b.lower[at + nd - 1] = b.lower[at + nd - 1].min(start);
                }
                b.upper[at + nd - 1] = b.upper[at + nd - 1].max(end);
            };
            // Equal neighbors form a run that is recorded once.
            let (mut run, mut start) = (usize::MAX, 0);
            for (x, &v) in lane.iter().enumerate() {
                let i = v.index(max_label);
                if i != run {
                    if run != usize::MAX {
                        flush(run, start, x);
                    }
                    (run, start) = (i, x);
                }
            }
            if run != usize::MAX {
                flush(run, start, lane.len());
            }
        };
        if nd == 1 {
            lane_scan(input.view().into_dimensionality().expect("1-D"), &coords);
            return b;
        }
        for p in planes {
            let plane = input.index_axis(Axis(0), p);
            coords[0] = p;
            let dims: Vec<usize> = plane.shape()[..nd - 2].to_vec();
            for (j, lane) in plane.lanes(Axis(nd - 2)).into_iter().enumerate() {
                let mut rest = j;
                for axis in (0..dims.len()).rev() {
                    coords[axis + 1] = rest % dims[axis];
                    rest /= dims[axis];
                }
                lane_scan(lane, &coords);
            }
        }
        b
    };
    let planes = input.shape()[0];
    let tasks = if nd == 1 || table > 1 << 18 {
        1
    } else {
        // An empty first axis still needs one task, which reports every label absent.
        planes.min(rayon::current_num_threads() * 4).max(1)
    };
    let step = planes.div_ceil(tasks);
    let merged = (0..tasks)
        .into_par_iter()
        .map(|t| scan(t * step..((t + 1) * step).min(planes)))
        .reduce_with(|mut a, b| {
            for (x, y) in a.lower.iter_mut().zip(&b.lower) {
                *x = (*x).min(*y);
            }
            for (x, y) in a.upper.iter_mut().zip(&b.upper) {
                *x = (*x).max(*y);
            }
            a
        })
        .expect("at least one task");
    Ok((0..max_label)
        .map(|i| {
            (merged.upper[i * nd + nd - 1] > 0).then(|| {
                (0..nd)
                    .map(|a| merged.lower[i * nd + a]..merged.upper[i * nd + a])
                    .collect()
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use crate::ndimage::measurements::*;
    use ndarray::arr2;

    #[test]
    fn labels_follow_first_voxel_and_connectivity() {
        let a = arr2(&[[1u8, 0, 1, 0], [0, 1, 0, 1], [1, 0, 0, 1]]).into_dyn();
        let (face, n) = label(&a.view(), 1).unwrap();
        assert_eq!(n, 5);
        assert_eq!(face.iter().copied().max(), Some(5));
        let (corner, n) = label(&a.view(), 2).unwrap();
        assert_eq!(n, 1);
        assert!(corner.iter().all(|&v| v <= 1));
    }

    #[test]
    fn a_component_joined_below_keeps_its_first_label() {
        // The two arms meet only in the last row, so they get separate provisional ids.
        let a = arr2(&[[1u8, 0, 1], [1, 0, 1], [1, 1, 1], [0, 0, 0], [1, 0, 0]]).into_dyn();
        let (labels, n) = label(&a.view(), 1).unwrap();
        assert_eq!(n, 2);
        assert_eq!(labels[[0, 2]], 1);
        assert_eq!(labels[[4, 0]], 2);
    }

    #[test]
    fn find_objects_ignores_labels_outside_the_range() {
        let a = arr2(&[[0i32, 2, 2], [3, 0, -1], [7, 0, 2]]).into_dyn();
        let found = find_objects(&a.view(), 3).unwrap();
        assert_eq!(found[0], None);
        assert_eq!(found[1], Some(vec![0..3, 1..3]));
        assert_eq!(found[2], Some(vec![1..2, 0..1]));
        assert_eq!(max_label(&a.view()).unwrap(), 7);
    }
}
