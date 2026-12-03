//! Euclidean distance transform: `distance_transform_edt`.
//!
//! A port of SciPy's `NI_EuclideanFeatureTransform`, the exact feature transform of Maurer,
//! Qi and Raghavan (2003) with SciPy's floating-point tie-breaking, followed by the
//! distance computation `distance_transform_edt` performs in NumPy.
//!
//! The transform sweeps the axes in order. The sweep along axis `d` gives every element of
//! a line the nearest of the features (nearest zero elements found so far) of that line.
//! Before this sweep, a feature shares its element's coordinates on every axis after `d`,
//! so SciPy's sums over those axes add exact zeros and each line needs only the squared
//! distance over the axes before `d`, summed in SciPy's order.

use crate::ndimage::filters::{fmadd, par_tiles};
use crate::{Error, Result};
use ndarray::{ArrayD, ArrayViewD, ArrayViewMut2, ArrayViewMut3, IxDyn};
use num_traits::Zero;
use rayon::prelude::*;

/// Elements per tile in the sweeps along strided axes.
const TILE: usize = 16;

/// Elements per task when splitting the features into one plane per axis.
const CHUNK: usize = 1 << 16;

/// The outputs of [`distance_transform_edt`].
#[derive(Clone, Debug)]
pub struct EdtResult {
    /// Distance from every element to the nearest zero element, in units of the sampling,
    /// when requested.
    pub distances: Option<ArrayD<f64>>,
    /// The feature transform, when requested: shape `(ndim, *input.shape)`, holding along
    /// each axis the index of the nearest zero element.
    pub indices: Option<ArrayD<i32>>,
}

/// Exact Euclidean distance transform, as `scipy.ndimage.distance_transform_edt`.
///
/// Nonzero elements are foreground and receive their distance to the nearest zero element,
/// with `sampling` giving the spacing along each axis (unit spacing when `None`). As in
/// SciPy, an input without zero elements gives every element the feature `(-1, 0, …, 0)`
/// and the distance to that point.
///
/// # Errors
/// [`Error::InvalidInput`] for a 0-d input, a request for neither output, a `sampling`
/// without one finite value per axis, or an axis longer than `i32::MAX`.
pub fn distance_transform_edt<T: Zero + Copy + Sync>(
    input: ArrayViewD<'_, T>,
    sampling: Option<&[f64]>,
    return_distances: bool,
    return_indices: bool,
) -> Result<EdtResult> {
    let shape = input.shape().to_vec();
    let rank = shape.len();
    let invalid = |message: &str| Err(Error::InvalidInput(message.into()));
    if rank == 0 {
        return invalid("distance_transform_edt needs an input with at least one axis");
    }
    if !return_distances && !return_indices {
        return invalid("at least one of return_distances/return_indices must be True");
    }
    let scale = match sampling {
        None => vec![1.0; rank],
        Some(values) if values.len() != rank => {
            return invalid("sampling must hold one spacing per input axis");
        }
        Some(values) if values.iter().any(|v| !v.is_finite()) => {
            return invalid("sampling must be finite");
        }
        Some(values) => values.to_vec(),
    };
    if shape.iter().any(|&n| i32::try_from(n).is_err()) {
        return invalid("distance_transform_edt supports axes of up to 2**31 - 1 elements");
    }
    let size: usize = shape.iter().product();
    let input = input.as_standard_layout();
    let input = input.as_slice().expect("standard layout is contiguous");
    let mut features = vec![0_i32; size * rank];
    let mut distances = return_distances.then(|| vec![0.0; size]);
    if size > 0 {
        if rank == 1 {
            for (i, (feature, value)) in features.iter_mut().zip(input).enumerate() {
                *feature = if value.is_zero() { i as i32 } else { -1 };
            }
        } else {
            sweep_first(input, &shape, &scale, &mut features);
            for axis in 1..rank - 1 {
                sweep_middle(axis, &shape, &scale, &mut features);
            }
        }
        sweep_last(
            &shape,
            &scale,
            &mut features,
            distances.as_deref_mut(),
            return_indices,
        );
    }
    let distances = distances.map(|distances| {
        ArrayD::from_shape_vec(IxDyn(&shape), distances).expect("one distance per element")
    });
    let indices = return_indices.then(|| feature_planes(&features, &shape));
    Ok(EdtResult { distances, indices })
}

/// A feature on the lower envelope of a line: its position and weight.
#[derive(Clone, Copy)]
struct Site {
    at: f64,
    weight: f64,
    index: usize,
}

/// Scratch for one line. `weights[i]` is the squared distance from position `i`'s feature
/// to the line over the axes swept before, or negative where position `i` has no feature.
struct Line {
    weights: Vec<f64>,
    stack: Vec<Site>,
    nearest: Vec<usize>,
}

impl Line {
    fn new(length: usize) -> Self {
        Self {
            weights: vec![0.0; length],
            stack: Vec::with_capacity(length),
            nearest: vec![0; length],
        }
    }

    /// SciPy's `_VoronoiFT` on this line, with spacing `scale` along it: set `nearest[i]`
    /// to the position whose feature is nearest to position `i`. Returns false, leaving
    /// `nearest` unset, when no position has a feature.
    fn envelope(&mut self, scale: f64) -> bool {
        let Self {
            weights,
            stack,
            nearest,
        } = self;
        stack.clear();
        for (index, &weight) in weights.iter().enumerate() {
            if weight < 0.0 {
                continue;
            }
            let at = index as f64;
            while let [.., second, last] = stack[..] {
                let a = (last.at - second.at) * scale;
                let b = (at - last.at) * scale;
                let c = a + b;
                // SciPy's `c * vR - b * uR - a * wR - a * b * c <= 0`, contracted as its
                // macOS arm64 build evaluates it.
                let t = fmadd(c, last.weight, -(b * second.weight));
                let t = fmadd(-a, weight, t);
                if fmadd(-(a * b), c, t) <= 0.0 {
                    break;
                }
                stack.pop();
            }
            stack.push(Site { at, weight, index });
        }
        if stack.is_empty() {
            return false;
        }
        // Positions are integers, so differences of their `f64` values are exact.
        let delta = |site: &Site, at: f64| {
            let t = (site.at - at) * scale;
            fmadd(t, t, site.weight)
        };
        let mut l = 0;
        for (i, out) in nearest.iter_mut().enumerate() {
            let at = i as f64;
            let mut d1 = delta(&stack[l], at);
            while let Some(next) = stack.get(l + 1) {
                let d2 = delta(next, at);
                if d1 <= d2 {
                    break;
                }
                d1 = d2;
                l += 1;
            }
            *out = stack[l].index;
        }
        true
    }

    /// [`Line::envelope`] for a line whose features all have weight zero, when `scale` is
    /// positive and the squared spacings over the line neither underflow nor overflow (see
    /// [`plain_spacing`]). SciPy's comparisons then pick the nearest feature, the lower
    /// position on ties, which two scans find directly.
    fn nearest_feature(&mut self) -> bool {
        let Self {
            weights, nearest, ..
        } = self;
        let mut previous = None;
        for (i, (out, &weight)) in nearest.iter_mut().zip(weights.iter()).enumerate() {
            if weight >= 0.0 {
                previous = Some(i);
            }
            *out = previous.unwrap_or(usize::MAX);
        }
        if previous.is_none() {
            return false;
        }
        let mut next = None;
        for (i, (out, &weight)) in nearest.iter_mut().zip(weights.iter()).enumerate().rev() {
            if weight >= 0.0 {
                next = Some(i);
            }
            match next {
                Some(next) if *out == usize::MAX || next - i < i - *out => *out = next,
                _ => {}
            }
        }
        true
    }
}

/// Whether SciPy's envelope comparisons along a line of `length` elements with spacing
/// `scale` reduce to integer distances when every feature has weight zero: the squares of
/// `d * scale` for `1 <= d < length` are then normal, finite and strictly increasing in
/// `d`, and the stack test `-(a * b) * c <= 0` never removes a feature.
fn plain_spacing(scale: f64, length: usize) -> bool {
    scale > 0.0 && (scale * scale).is_normal() && (length as f64 * scale).powi(2).is_finite()
}

/// Squared distances over the axes before `axis` from `feature` to the element at
/// `position`: summed with SciPy's fused multiply-adds, or -1 when the element has no
/// feature yet, and summed as NumPy sums them in `distance_transform_edt`.
#[inline]
fn partial(feature: &[i32], position: &[usize], axis: usize, scale: &[f64]) -> (f64, f64) {
    if feature[0] < 0 {
        return (-1.0, 0.0);
    }
    let (mut fused, mut plain) = (0.0, 0.0);
    for ((&f, &p), &s) in feature[..axis].iter().zip(position).zip(scale) {
        let t = (i64::from(f) - p as i64) as f64 * s;
        fused = fmadd(t, t, fused);
        plain += t * t;
    }
    (fused, plain)
}

/// `sqrt(sum(((feature - position) * sampling) ** 2))` rounded as NumPy evaluates it in
/// `distance_transform_edt`: every squared term rounded, then added over the axes in order.
#[inline]
fn distance(feature: &[i32], position: &[usize], scale: &[f64]) -> f64 {
    let mut sum = 0.0;
    for ((&f, &p), &s) in feature.iter().zip(position).zip(scale) {
        let t = (i64::from(f) - p as i64) as f64 * s;
        sum += t * t;
    }
    sum.sqrt()
}

/// Write the C-order coordinates of flat `index` within `shape` into `coordinates`.
fn unravel(mut index: usize, shape: &[usize], coordinates: &mut [usize]) {
    for (coordinate, &n) in coordinates.iter_mut().zip(shape).rev() {
        *coordinate = index % n;
        index /= n;
    }
}

/// The rows of a tile as slices.
fn tile_rows<'a>(tile: &'a mut ArrayViewMut2<'_, i32>) -> Vec<&'a mut [i32]> {
    tile.rows_mut()
        .into_iter()
        .map(|row| row.into_slice().expect("tile rows are contiguous"))
        .collect()
}

/// The sweep along axis 0, reading the input. Every element's feature becomes the nearest
/// zero element of its axis-0 line, or `(-1, 0, …, 0)` when the line has none.
fn sweep_first<T: Zero + Copy + Sync>(
    input: &[T],
    shape: &[usize],
    scale: &[f64],
    features: &mut [i32],
) {
    let rank = shape.len();
    let length = shape[0];
    let inner = input.len() / length;
    let view = ArrayViewMut3::from_shape((1, length, inner * rank), features)
        .expect("rank features per element");
    par_tiles(view, TILE * rank, &|_, first, mut tile| {
        // Work on a copy of the tile so that each strided row is visited once.
        let stride = tile.ncols();
        let (first, width) = (first / rank, stride / rank);
        let background: Vec<bool> = (0..length)
            .flat_map(|t| {
                input[t * inner + first..][..width]
                    .iter()
                    .map(|v| v.is_zero())
            })
            .collect();
        let mut after = vec![0_i32; length * stride];
        let mut line = Line::new(length);
        let mut position = vec![0; rank];
        let plain = plain_spacing(scale[0], length);
        for column in 0..width {
            for (t, weight) in line.weights.iter_mut().enumerate() {
                *weight = if background[t * width + column] {
                    0.0
                } else {
                    -1.0
                };
            }
            let found = if plain {
                line.nearest_feature()
            } else {
                line.envelope(scale[0])
            };
            unravel(first + column, &shape[1..], &mut position[1..]);
            for (t, row) in after.chunks_exact_mut(stride).enumerate() {
                let feature = &mut row[column * rank..][..rank];
                if found {
                    feature[0] = line.nearest[t] as i32;
                    for (f, &p) in feature[1..].iter_mut().zip(&position[1..]) {
                        *f = p as i32;
                    }
                } else {
                    feature[0] = -1;
                }
            }
        }
        for (row, values) in tile_rows(&mut tile)
            .into_iter()
            .zip(after.chunks_exact(stride))
        {
            row.copy_from_slice(values);
        }
    });
}

/// The sweep along `axis`, strictly between the first and the last axis, in place.
fn sweep_middle(axis: usize, shape: &[usize], scale: &[f64], features: &mut [i32]) {
    let rank = shape.len();
    let length = shape[axis];
    let outer: usize = shape[..axis].iter().product();
    let inner: usize = shape[axis + 1..].iter().product();
    let view = ArrayViewMut3::from_shape((outer, length, inner * rank), features)
        .expect("rank features per element");
    par_tiles(view, TILE * rank, &|index, _, mut tile| {
        // Work on a copy of the tile so that each strided row is visited once.
        let stride = tile.ncols();
        let mut rows = tile_rows(&mut tile);
        let before = rows.concat();
        let mut after = before.clone();
        let mut line = Line::new(length);
        let mut position = vec![0; axis];
        unravel(index, &shape[..axis], &mut position);
        for column in (0..stride).step_by(rank) {
            let feature = |t: usize| &before[t * stride + column..][..rank];
            for (t, weight) in line.weights.iter_mut().enumerate() {
                *weight = partial(feature(t), &position, axis, scale).0;
            }
            if line.envelope(scale[axis]) {
                for (row, &nearest) in after.chunks_exact_mut(stride).zip(&line.nearest) {
                    row[column..][..rank].copy_from_slice(feature(nearest));
                }
            }
        }
        for (row, values) in rows.iter_mut().zip(after.chunks_exact(stride)) {
            row.copy_from_slice(values);
        }
    });
}

/// Per-thread scratch of the last sweep.
struct LastScratch {
    line: Line,
    /// NumPy's sum over the axes before the last for each element's feature.
    sums: Vec<f64>,
    before: Vec<i32>,
    position: Vec<usize>,
}

/// The sweep along the last axis, whose lines are contiguous. Writes the distance from
/// every element to its final feature, and the features themselves when `keep` is set.
fn sweep_last(
    shape: &[usize],
    scale: &[f64],
    features: &mut [i32],
    distances: Option<&mut [f64]>,
    keep: bool,
) {
    let rank = shape.len();
    let axis = rank - 1;
    let length = shape[axis];
    let scratch = || LastScratch {
        line: Line::new(length),
        sums: vec![0.0; length],
        before: Vec::with_capacity(length * rank),
        position: vec![0; rank],
    };
    let sweep =
        |s: &mut LastScratch, index: usize, features: &mut [i32], distances: Option<&mut [f64]>| {
            let LastScratch {
                line,
                sums,
                before,
                position,
            } = s;
            unravel(index, &shape[..axis], &mut position[..axis]);
            let source: &[i32] = if keep {
                before.clear();
                before.extend_from_slice(features);
                before
            } else {
                features
            };
            for (t, (weight, sum)) in line.weights.iter_mut().zip(sums.iter_mut()).enumerate() {
                (*weight, *sum) = partial(&source[t * rank..][..rank], position, axis, scale);
            }
            let found = line.envelope(scale[axis]);
            if let Some(distances) = distances {
                for (t, distance_out) in distances.iter_mut().enumerate() {
                    *distance_out = if found {
                        // The feature found at position `g` lies at `g` along this axis.
                        let g = line.nearest[t];
                        let last = (g as f64 - t as f64) * scale[axis];
                        (sums[g] + last * last).sqrt()
                    } else {
                        position[axis] = t;
                        distance(&source[t * rank..][..rank], position, scale)
                    };
                }
            }
            if keep && found {
                for (t, feature) in features.chunks_exact_mut(rank).enumerate() {
                    feature.copy_from_slice(&before[line.nearest[t] * rank..][..rank]);
                }
            }
        };
    let lines = features.par_chunks_mut(length * rank).enumerate();
    match distances {
        Some(distances) => lines
            .zip(distances.par_chunks_mut(length))
            .for_each_init(scratch, |s, ((index, features), distances)| {
                sweep(s, index, features, Some(distances))
            }),
        None => lines.for_each_init(scratch, |s, (index, features)| {
            sweep(s, index, features, None);
        }),
    }
}

/// The features as SciPy returns them: one plane of indices per axis.
fn feature_planes(features: &[i32], shape: &[usize]) -> ArrayD<i32> {
    let rank = shape.len();
    let size = features.len() / rank;
    let mut planes = vec![0; features.len()];
    if size > 0 {
        for (axis, plane) in planes.chunks_mut(size).enumerate() {
            plane
                .par_chunks_mut(CHUNK)
                .enumerate()
                .for_each(|(chunk, out)| {
                    let first = chunk * CHUNK;
                    for (offset, index) in out.iter_mut().enumerate() {
                        *index = features[(first + offset) * rank + axis];
                    }
                });
        }
    }
    let dims: Vec<usize> = std::iter::once(rank).chain(shape.iter().copied()).collect();
    ArrayD::from_shape_vec(IxDyn(&dims), planes).expect("one plane per axis")
}

#[cfg(test)]
mod tests {
    use crate::ndimage::distance::*;
    use ndarray::{Array2, Axis};

    #[test]
    fn matches_the_scipy_documentation_example() {
        let input = Array2::from_shape_vec(
            (5, 5),
            vec![
                0, 1, 1, 1, 1, 0, 0, 1, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1, 1, 0, 0, 1, 1, 0, 0,
            ],
        )
        .unwrap()
        .into_dyn();
        let result = distance_transform_edt(input.view(), None, true, true).unwrap();
        let indices = result.indices.unwrap();
        // `distance_transform_edt(a, return_indices=True)` in SciPy's docstring.
        let rows = [
            0, 0, 1, 1, 3, 1, 1, 1, 1, 3, 2, 2, 1, 3, 3, 3, 3, 4, 4, 3, 4, 4, 4, 4, 4,
        ];
        let columns = [
            0, 0, 1, 1, 4, 0, 1, 1, 1, 4, 0, 0, 1, 4, 4, 0, 0, 3, 3, 4, 0, 0, 3, 3, 4,
        ];
        assert_eq!(
            indices
                .index_axis(Axis(0), 0)
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            rows
        );
        assert_eq!(
            indices
                .index_axis(Axis(0), 1)
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            columns
        );
        let distances = result.distances.unwrap();
        for ((i, j), &d) in distances
            .into_dimensionality::<ndarray::Ix2>()
            .unwrap()
            .indexed_iter()
        {
            let (dy, dx) = (rows[i * 5 + j] - i as i32, columns[i * 5 + j] - j as i32);
            assert_eq!(d, f64::from(dy * dy + dx * dx).sqrt());
        }
    }

    #[test]
    fn input_without_background_measures_to_minus_one_like_scipy() {
        let input = ndarray::ArrayD::<f64>::ones(IxDyn(&[2, 3]));
        let result = distance_transform_edt(input.view(), Some(&[2.0, 0.5]), true, true).unwrap();
        let indices = result.indices.unwrap();
        assert!(indices.index_axis(Axis(0), 0).iter().all(|&v| v == -1));
        assert!(indices.index_axis(Axis(0), 1).iter().all(|&v| v == 0));
        let distances = result.distances.unwrap();
        // Element (1, 2) measures to (-1, 0): offsets (-2 * 2.0, -2 * 0.5).
        assert_eq!(distances[[1, 2]], (4.0_f64 * 4.0 + 1.0 * 1.0).sqrt());
    }
}
