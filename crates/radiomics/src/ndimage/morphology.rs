//! Binary morphology: erosion, dilation, opening, propagation and hole filling.
//!
//! The functions reproduce `scipy.ndimage` 1.18 for structuring elements of face, edge
//! or corner connectivity (`generate_binary_structure(ndim, connectivity)`), origin 0,
//! and a `mask` that keeps the input values outside it. An input voxel is true when it is
//! nonzero. Results are `u8` arrays holding 0 or 1, ready to view as booleans.
//!
//! One pass scans each row of the last axis against the rows its structuring element
//! reaches and runs on rayon workers. Dilation and erosion that repeat until nothing
//! changes, propagation and hole filling grow the result by a run-based flood fill from
//! the voxels the first pass changed, which gives the result of repeating the pass.

use crate::{Error, Result};
use ndarray::{ArrayD, ArrayViewD, IxDyn};
use rayon::prelude::*;
use std::borrow::Cow;

/// Element types whose nonzero values are true.
pub trait Truthy: Copy + Send + Sync + 'static {
    /// The elements of `view` in C order, as bytes that are zero exactly for zero elements.
    /// Borrows when the view is contiguous and already bytes.
    fn bytes<'a>(view: &'a ArrayViewD<'_, Self>) -> Cow<'a, [u8]>;
}

impl Truthy for u8 {
    fn bytes<'a>(view: &'a ArrayViewD<'_, Self>) -> Cow<'a, [u8]> {
        match view.as_slice() {
            Some(slice) => Cow::Borrowed(slice),
            None => Cow::Owned(view.iter().copied().collect()),
        }
    }
}

macro_rules! truthy {
    ($($type:ty),*) => {$(
        impl Truthy for $type {
            fn bytes<'a>(view: &'a ArrayViewD<'_, Self>) -> Cow<'a, [u8]> {
                Cow::Owned(match view.as_slice() {
                    Some(slice) => slice.par_iter().map(|&v| u8::from(v != 0 as $type)).collect(),
                    None => view.iter().map(|&v| u8::from(v != 0 as $type)).collect(),
                })
            }
        }
    )*};
}
truthy!(i8, u16, i16, u32, i32, u64, i64, f32, f64);

/// The nonzero elements of `view` as an array of 0 and 1.
pub fn nonzero<T: Truthy>(view: &ArrayViewD<'_, T>) -> ArrayD<u8> {
    let bytes = T::bytes(view).into_owned();
    ArrayD::from_shape_vec(IxDyn(view.shape()), bytes).expect("view shape")
}

/// One row-to-row relation of a structuring element: a step over the axes before the last,
/// with the span of last-axis offsets it carries.
pub(crate) struct RowOffset {
    /// Nonzero steps as (axis among the leading axes, -1 or 1); empty for the row itself.
    pub steps: Vec<(usize, i8)>,
    /// Row-index distance to the neighboring row.
    pub delta: isize,
    /// Whether last-axis offsets -1 and 1 join the offset 0.
    pub wide: bool,
    /// Whether the neighboring row precedes this one in C order.
    pub earlier: bool,
}

/// The rows of an array as lines along its last axis, and the rows a structuring element of
/// a given connectivity reaches from each.
pub(crate) struct Grid {
    /// Length of the last axis.
    pub len: usize,
    /// Number of rows.
    pub rows: usize,
    /// Extent of the leading axes.
    pub lead: Vec<usize>,
    /// Row-index stride of each leading axis.
    pub stride: Vec<usize>,
    /// The row relations of the structuring element, including the row itself.
    pub offsets: Vec<RowOffset>,
}

impl Grid {
    /// Describe `dims` for the structuring element `generate_binary_structure(ndim, connectivity)`.
    pub fn new(dims: &[usize], connectivity: usize) -> Result<Self> {
        if dims.is_empty() {
            return Err(Error::InvalidInput(
                "input must have at least one dimension".into(),
            ));
        }
        if !(1..=dims.len()).contains(&connectivity) {
            return Err(Error::InvalidInput(format!(
                "connectivity must be between 1 and {} for a {}-dimensional input",
                dims.len(),
                dims.len()
            )));
        }
        let total = dims.iter().try_fold(1usize, |a, &d| a.checked_mul(d));
        if total.is_none_or(|n| n >= u32::MAX as usize) {
            return Err(Error::InvalidInput("input is too large".into()));
        }
        let (&len, lead) = dims.split_last().expect("nonempty dims");
        let mut stride = vec![1usize; lead.len()];
        for axis in (0..lead.len().saturating_sub(1)).rev() {
            stride[axis] = stride[axis + 1] * lead[axis + 1];
        }
        let mut offsets = Vec::new();
        let mut step = vec![-1i8; lead.len()];
        loop {
            let reach = step.iter().filter(|&&s| s != 0).count();
            if reach <= connectivity {
                let steps: Vec<(usize, i8)> = step
                    .iter()
                    .enumerate()
                    .filter(|&(_, &s)| s != 0)
                    .map(|(axis, &s)| (axis, s))
                    .collect();
                let delta = steps
                    .iter()
                    .map(|&(axis, s)| isize::from(s) * stride[axis] as isize)
                    .sum();
                offsets.push(RowOffset {
                    earlier: steps.first().is_some_and(|&(_, s)| s < 0),
                    wide: reach < connectivity,
                    steps,
                    delta,
                });
            }
            // Odometer over {-1, 0, 1} in every leading axis.
            let mut axis = step.len();
            loop {
                if axis == 0 {
                    return Ok(Self {
                        len,
                        rows: lead.iter().product(),
                        lead: lead.to_vec(),
                        stride,
                        offsets,
                    });
                }
                axis -= 1;
                if step[axis] < 1 {
                    step[axis] += 1;
                    break;
                }
                step[axis] = -1;
            }
        }
    }

    /// Fill `coords` with the leading-axis coordinates of `row`.
    pub fn coords(&self, row: usize, coords: &mut [usize]) {
        for axis in 0..self.lead.len() {
            coords[axis] = row / self.stride[axis] % self.lead[axis];
        }
    }

    /// The row `offset` away from the row at `coords`, or `None` outside the array.
    pub fn neighbor(&self, row: usize, coords: &[usize], offset: &RowOffset) -> Option<usize> {
        for &(axis, s) in &offset.steps {
            if (s < 0 && coords[axis] == 0) || (s > 0 && coords[axis] + 1 == self.lead[axis]) {
                return None;
            }
        }
        Some((row as isize + offset.delta) as usize)
    }

    /// Rows per parallel task.
    fn chunk_rows(&self) -> usize {
        let tasks = rayon::current_num_threads() * 4;
        self.rows.div_ceil(tasks).max(8192usize.div_ceil(self.len))
    }
}

/// One scan of the structuring element over `src`, written to `dst`. `flip` is 0 for
/// erosion and 1 for dilation, which is erosion of the complement; `border` is the value
/// beyond the array in the domain of the operation. Outside `mask`, voxels keep their
/// input values. Returns whether any voxel changed.
fn pass(
    grid: &Grid,
    src: &[u8],
    dst: &mut [u8],
    mask: Option<&[u8]>,
    border: bool,
    flip: u8,
) -> bool {
    let len = grid.len;
    let outside = u8::from(border) ^ flip;
    let chunk_rows = grid.chunk_rows();
    dst.par_chunks_mut(chunk_rows * len)
        .enumerate()
        .map(|(chunk, dst)| {
            let mut coords = vec![0usize; grid.lead.len()];
            let mut changed = 0u8;
            for (k, row) in dst.chunks_exact_mut(len).enumerate() {
                let r = chunk * chunk_rows + k;
                let own = &src[r * len..][..len];
                grid.coords(r, &mut coords);
                for (a, &b) in row.iter_mut().zip(own) {
                    *a = u8::from(b != 0) ^ flip;
                }
                let mut dead = false;
                for offset in &grid.offsets {
                    let nb = if offset.steps.is_empty() {
                        own
                    } else if let Some(n) = grid.neighbor(r, &coords, offset) {
                        &src[n * len..][..len]
                    } else {
                        if outside == 0 {
                            dead = true;
                            break;
                        }
                        continue;
                    };
                    if !offset.steps.is_empty() {
                        for (a, &b) in row.iter_mut().zip(nb) {
                            *a &= u8::from(b != 0) ^ flip;
                        }
                    }
                    if offset.wide {
                        for (a, &b) in row[1..].iter_mut().zip(nb) {
                            *a &= u8::from(b != 0) ^ flip;
                        }
                        row[0] &= outside;
                        for (a, &b) in row.iter_mut().zip(&nb[1..]) {
                            *a &= u8::from(b != 0) ^ flip;
                        }
                        row[len - 1] &= outside;
                    }
                }
                if dead {
                    row.fill(0);
                }
                match mask {
                    None => {
                        for (a, &b) in row.iter_mut().zip(own) {
                            *a ^= flip;
                            changed |= *a ^ u8::from(b != 0);
                        }
                    }
                    Some(mask) => {
                        let mask = &mask[r * len..][..len];
                        for ((a, &b), &m) in row.iter_mut().zip(own).zip(mask) {
                            let before = u8::from(b != 0);
                            *a = if m != 0 { *a ^ flip } else { before };
                            changed |= *a ^ before;
                        }
                    }
                }
            }
            changed != 0
        })
        .reduce(|| false, |a, b| a | b)
}

/// A run of voxels `x0..=x1` in one row.
type Run = [u32; 3];

/// Grow the voxels marked `mark` into the neighboring voxels equal to `free` that lie in
/// `mask`, from the runs on `stack`, until none remain.
fn flood(
    grid: &Grid,
    out: &mut [u8],
    mask: Option<&[u8]>,
    free: u8,
    mark: u8,
    mut stack: Vec<Run>,
) {
    let len = grid.len;
    let open = |out: &[u8], i: usize| out[i] == free && mask.is_none_or(|m| m[i] != 0);
    let mut coords = vec![0usize; grid.lead.len()];
    while let Some([r, x0, x1]) = stack.pop() {
        let (r, mut a, mut b) = (r as usize, x0 as usize, x1 as usize);
        let base = r * len;
        while a > 0 && open(out, base + a - 1) {
            a -= 1;
            out[base + a] = mark;
        }
        while b + 1 < len && open(out, base + b + 1) {
            b += 1;
            out[base + b] = mark;
        }
        grid.coords(r, &mut coords);
        for offset in grid.offsets.iter().filter(|o| !o.steps.is_empty()) {
            let Some(n) = grid.neighbor(r, &coords, offset) else {
                continue;
            };
            let base = n * len;
            let reach = usize::from(offset.wide);
            let end = (b + reach).min(len - 1);
            let mut x = a.saturating_sub(reach);
            while x <= end {
                if open(out, base + x) {
                    let start = x;
                    while x < len && open(out, base + x) {
                        out[base + x] = mark;
                        x += 1;
                    }
                    stack.push([n as u32, start as u32, (x - 1) as u32]);
                } else {
                    x += 1;
                }
            }
        }
    }
}

/// Repeat the pass until nothing changes, by one pass and a flood from the voxels it set.
fn converge(grid: &Grid, src: &[u8], mask: Option<&[u8]>, border: bool, flip: u8) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    pass(grid, src, &mut out, mask, border, flip);
    // Voxels equal to `flip` are the ones the operation grows.
    let len = grid.len;
    let stack = out
        .par_chunks(len)
        .zip(src.par_chunks(len))
        .enumerate()
        .flat_map_iter(|(r, (new, old))| {
            let mut runs = Vec::new();
            let mut x = 0;
            while x < len {
                if new[x] == flip && u8::from(old[x] != 0) != flip {
                    let start = x;
                    while x < len && new[x] == flip && u8::from(old[x] != 0) != flip {
                        x += 1;
                    }
                    runs.push([r as u32, start as u32, (x - 1) as u32]);
                } else {
                    x += 1;
                }
            }
            runs
        })
        .collect();
    flood(grid, &mut out, mask, flip ^ 1, flip, stack);
    out
}

/// Apply the pass `iterations` times, or until nothing changes when `iterations < 1`.
fn repeat(
    grid: &Grid,
    src: &[u8],
    mask: Option<&[u8]>,
    border: bool,
    flip: u8,
    iterations: i64,
) -> Vec<u8> {
    if iterations < 1 {
        return converge(grid, src, mask, border, flip);
    }
    let mut current = vec![0u8; src.len()];
    let mut changed = pass(grid, src, &mut current, mask, border, flip);
    if iterations > 1 && changed {
        let mut next = vec![0u8; src.len()];
        for _ in 1..iterations {
            changed = pass(grid, &current, &mut next, mask, border, flip);
            if !changed {
                break;
            }
            std::mem::swap(&mut current, &mut next);
        }
    }
    current
}

/// Check the mask against the input and return its bytes.
fn mask_bytes<'a>(
    mask: Option<&'a ArrayViewD<'_, u8>>,
    shape: &[usize],
) -> Result<Option<Cow<'a, [u8]>>> {
    mask.map(|mask| {
        if mask.shape() != shape {
            return Err(Error::InvalidInput(
                "mask and input must have equal shapes".into(),
            ));
        }
        Ok(u8::bytes(mask))
    })
    .transpose()
}

fn output(shape: &[usize], bytes: Vec<u8>) -> ArrayD<u8> {
    ArrayD::from_shape_vec(IxDyn(shape), bytes).expect("input shape")
}

/// Shared setup of the erosion family: the grid, input bytes and mask bytes, then `body`.
fn with_bytes<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
    mask: Option<&ArrayViewD<'_, u8>>,
    body: impl FnOnce(&Grid, &[u8], Option<&[u8]>) -> Vec<u8>,
) -> Result<ArrayD<u8>> {
    let grid = Grid::new(input.shape(), connectivity)?;
    let mask = mask_bytes(mask, input.shape())?;
    if input.is_empty() {
        return Ok(output(input.shape(), Vec::new()));
    }
    let bytes = T::bytes(input);
    Ok(output(input.shape(), body(&grid, &bytes, mask.as_deref())))
}

/// `scipy.ndimage.binary_erosion` with `structure=generate_binary_structure(ndim,
/// connectivity)` and origin 0. `iterations < 1` repeats until the result stops changing.
/// A voxel outside `mask` (zero) keeps its input value; `border_value` is the value beyond
/// the array.
pub fn binary_erosion<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
    iterations: i64,
    mask: Option<&ArrayViewD<'_, u8>>,
    border_value: bool,
) -> Result<ArrayD<u8>> {
    with_bytes(input, connectivity, mask, |grid, src, mask| {
        repeat(grid, src, mask, border_value, 0, iterations)
    })
}

/// `scipy.ndimage.binary_dilation` with `structure=generate_binary_structure(ndim,
/// connectivity)` and origin 0. The structure is symmetric, so reflecting it changes
/// nothing. See [`binary_erosion`] for the other arguments.
pub fn binary_dilation<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
    iterations: i64,
    mask: Option<&ArrayViewD<'_, u8>>,
    border_value: bool,
) -> Result<ArrayD<u8>> {
    with_bytes(input, connectivity, mask, |grid, src, mask| {
        repeat(grid, src, mask, border_value, 1, iterations)
    })
}

/// `scipy.ndimage.binary_opening`: [`binary_erosion`] then [`binary_dilation`], each with
/// `iterations`, `mask` and `border_value`.
pub fn binary_opening<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
    iterations: i64,
    mask: Option<&ArrayViewD<'_, u8>>,
    border_value: bool,
) -> Result<ArrayD<u8>> {
    with_bytes(input, connectivity, mask, |grid, src, mask| {
        let eroded = repeat(grid, src, mask, border_value, 0, iterations);
        repeat(grid, &eroded, mask, border_value, 1, iterations)
    })
}

/// `scipy.ndimage.binary_propagation`: dilation repeated until it stops changing, so the
/// true voxels of `input`, and the border when `border_value` is set, spread through `mask`.
pub fn binary_propagation<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
    mask: Option<&ArrayViewD<'_, u8>>,
    border_value: bool,
) -> Result<ArrayD<u8>> {
    binary_dilation(input, connectivity, -1, mask, border_value)
}

/// `scipy.ndimage.binary_fill_holes`: the voxels of `input` and the background not
/// reachable from the array border through background.
pub fn binary_fill_holes<T: Truthy>(
    input: &ArrayViewD<'_, T>,
    connectivity: usize,
) -> Result<ArrayD<u8>> {
    let grid = Grid::new(input.shape(), connectivity)?;
    if input.is_empty() {
        return Ok(output(input.shape(), Vec::new()));
    }
    let mut out = T::bytes(input).into_owned();
    out.par_iter_mut().for_each(|v| *v = u8::from(*v != 0));
    let len = grid.len;
    // Background voxels on the array border start the fill.
    let mut stack = Vec::new();
    let mut coords = vec![0usize; grid.lead.len()];
    for r in 0..grid.rows {
        grid.coords(r, &mut coords);
        let edge_row = coords
            .iter()
            .zip(&grid.lead)
            .any(|(&c, &n)| c == 0 || c + 1 == n);
        let row = &mut out[r * len..][..len];
        if edge_row {
            let mut x = 0;
            while x < len {
                if row[x] == 0 {
                    let start = x;
                    while x < len && row[x] == 0 {
                        row[x] = 2;
                        x += 1;
                    }
                    stack.push([r as u32, start as u32, (x - 1) as u32]);
                } else {
                    x += 1;
                }
            }
        } else {
            for x in [0, len - 1] {
                if row[x] == 0 {
                    row[x] = 2;
                    stack.push([r as u32, x as u32, x as u32]);
                }
            }
        }
    }
    flood(&grid, &mut out, None, 0, 2, stack);
    out.par_iter_mut().for_each(|v| *v = u8::from(*v != 2));
    Ok(output(input.shape(), out))
}

#[cfg(test)]
mod tests {
    use crate::ndimage::morphology::*;
    use ndarray::{Array2, arr1, arr2};

    fn view(a: &Array2<u8>) -> ArrayViewD<'_, u8> {
        a.view().into_dyn()
    }

    #[test]
    fn erosion_and_dilation_use_the_border_value() {
        let a = Array2::from_elem((3, 3), 1u8);
        let eroded = binary_erosion(&view(&a), 1, 1, None, false).unwrap();
        assert_eq!(eroded.sum(), 1);
        let kept = binary_erosion(&view(&a), 1, 1, None, true).unwrap();
        assert_eq!(kept.sum(), 9);
        let z = Array2::<u8>::zeros((3, 3));
        let grown = binary_dilation(&view(&z), 2, 1, None, true).unwrap();
        assert_eq!(grown.sum(), 8);
    }

    #[test]
    fn mask_keeps_input_values_outside_it() {
        let a = arr1(&[1u8, 1, 1, 1, 1]).into_dyn();
        let m = arr1(&[1u8, 1, 0, 1, 1]).into_dyn();
        let eroded = binary_erosion(&a.view(), 1, 1, Some(&m.view()), false).unwrap();
        assert_eq!(eroded.as_slice().unwrap(), &[0, 1, 1, 1, 0]);
    }

    #[test]
    fn propagation_reaches_seeds_through_the_mask_only() {
        let seed = arr1(&[1u8, 0, 0, 0, 0, 0]).into_dyn();
        let m = arr1(&[1u8, 1, 1, 0, 1, 1]).into_dyn();
        let out = binary_propagation(&seed.view(), 1, Some(&m.view()), false).unwrap();
        assert_eq!(out.as_slice().unwrap(), &[1, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn fill_holes_keeps_border_background() {
        let a = arr2(&[[0u8, 1, 1, 1, 0], [0, 1, 0, 1, 0], [0, 1, 1, 1, 0]]);
        let out = binary_fill_holes(&view(&a), 1).unwrap();
        assert_eq!(out.sum(), 9);
    }
}
