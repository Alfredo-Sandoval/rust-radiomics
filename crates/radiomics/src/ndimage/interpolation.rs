//! Interpolation: `map_coordinates` and `affine_transform`.
//!
//! Both functions port `NI_GeometricTransform` from SciPy 1.18.1, and `affine_transform`
//! with a diagonal matrix ports `NI_ZoomShift`, for spline orders 0, 1 and 3 in the
//! `'constant'` and `'nearest'` modes. Each output value is formed with the same
//! floating-point operations in the same order as SciPy, so results match it bit for bit:
//!
//! - In `'constant'` mode a point outside `[0, n - 1]` along any axis, however slightly,
//!   takes `cval`. In `'nearest'` mode no point is outside: taps past an edge read the edge.
//! - Order 1 uses the weights `w0 = 1 - (x - floor(x))` and `w1 = 1 - w0`. At the last
//!   sample of an axis in `'constant'` mode, the zero-weight tap past the end reads the
//!   mirrored neighbor `n - 2`, so a NaN or infinity there still reaches the result.
//! - Corner contributions are accumulated from 0.0 with the last axis varying fastest,
//!   each as `value * w_axis0 * w_axis1 * ...` multiplied left to right.
//! - The `f64` result is stored as [`OutputElement`] describes.

use crate::error::{Error, Result};
use crate::ndimage::cubic;
use crate::ndimage::filters::fmadd;
use ndarray::{ArrayBase, ArrayD, ArrayViewD, Axis, Data, Ix2, IxDyn, s};
use num_traits::AsPrimitive;
use rayon::prelude::*;

/// How points near or outside the input boundary are handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendMode {
    /// SciPy `mode='constant'`: a point outside `[0, n - 1]` along any axis takes `cval`.
    Constant,
    /// SciPy `mode='nearest'`: taps outside the input read the nearest edge sample.
    Nearest,
}

/// An output element type, stored from the interpolated `f64` the way SciPy stores it.
///
/// Signed integers round half away from zero, unsigned integers round half up and clamp
/// negative values to 0, both saturate at the type's range and store NaN as 0. `f32`
/// rounds to nearest and `f64` is stored unchanged.
pub trait OutputElement: Copy + Default + Send + Sync + 'static {
    /// Convert one interpolated value.
    fn from_interpolated(value: f64) -> Self;
}

// Rust's float-to-integer `as` saturates and maps NaN to 0, which reproduces the clamps
// in SciPy's CASE_INTERP_OUT_INT/UINT and the AArch64 conversion of NaN.
macro_rules! signed_output {
    ($($t:ty),*) => {$(
        impl OutputElement for $t {
            #[inline]
            fn from_interpolated(value: f64) -> Self {
                (if value > 0.0 { value + 0.5 } else { value - 0.5 }) as $t
            }
        }
    )*};
}

macro_rules! unsigned_output {
    ($($t:ty),*) => {$(
        impl OutputElement for $t {
            #[inline]
            fn from_interpolated(value: f64) -> Self {
                (if value > 0.0 { value + 0.5 } else { 0.0 }) as $t
            }
        }
    )*};
}

signed_output!(i8, i16, i32, i64);
unsigned_output!(u8, u16, u32, u64);

impl OutputElement for f32 {
    #[inline]
    fn from_interpolated(value: f64) -> Self {
        value as f32
    }
}

impl OutputElement for f64 {
    #[inline]
    fn from_interpolated(value: f64) -> Self {
        value
    }
}

/// Sample `input` at `coordinates`, like `scipy.ndimage.map_coordinates`.
///
/// `coordinates` has shape `(input.ndim(), *output_shape)`: entry `[a, p...]` is the
/// position of output point `p` along input axis `a`. `order` is the spline order, 0
/// (nearest sample, halves rounding up), 1 (linear) or 3 (cubic B-spline). Order 3
/// prefilters the input. For existing coefficients use [`map_coordinates_with_prefilter`].
///
/// # Errors
///
/// [`Error::InvalidInput`] for another order, a 0-d input, coordinates whose first axis
/// does not match the input rank or that have no output axes, an empty input in
/// [`ExtendMode::Nearest`], or a tap count that overflows `usize`.
/// [`Error::Memory`] if the coefficient grid or output exceeds its allocation limit.
pub fn map_coordinates<T, O>(
    input: ArrayViewD<'_, T>,
    coordinates: ArrayViewD<'_, f64>,
    order: usize,
    mode: ExtendMode,
    cval: f64,
) -> Result<ArrayD<O>>
where
    T: AsPrimitive<f64> + Send + Sync,
    O: OutputElement,
{
    map_coordinates_with_prefilter(input, coordinates, order, mode, cval, true)
}

/// Like [`map_coordinates`], with explicit control of the cubic spline prefilter.
/// Pass `false` to sample coefficients directly. Orders 0 and 1 ignore this flag.
pub fn map_coordinates_with_prefilter<T, O>(
    input: ArrayViewD<'_, T>,
    coordinates: ArrayViewD<'_, f64>,
    order: usize,
    mode: ExtendMode,
    cval: f64,
    prefilter: bool,
) -> Result<ArrayD<O>>
where
    T: AsPrimitive<f64> + Send + Sync,
    O: OutputElement,
{
    if input.ndim() < 1 || coordinates.ndim() < 2 {
        return Err(invalid("input and output rank must be > 0"));
    }
    if coordinates.len_of(Axis(0)) != input.ndim() {
        return Err(invalid(format!(
            "coordinates must have shape ({}, ...) for a {}-d input, got {:?}",
            input.ndim(),
            input.ndim(),
            coordinates.shape()
        )));
    }
    let output_shape = coordinates.shape()[1..].to_vec();
    let points = output_shape.iter().product::<usize>();
    let input = input.as_standard_layout();
    let coordinates = coordinates.as_standard_layout();
    let grid = Grid::new(
        contiguous(&input),
        input.shape(),
        order,
        prefilter,
        mode,
        cval,
        points,
    )?;
    let plan = Coordinates {
        grid,
        coordinates: contiguous(&coordinates),
        points,
    };
    fill(&output_shape, &plan)
}

/// Resample `input` on the grid `output_shape` through an affine map, like
/// `scipy.ndimage.affine_transform`.
///
/// Output index `o` samples the input at `matrix @ o + offset`. `matrix` has one of
/// SciPy's shapes for an input of rank `n`:
///
/// - `(n, m)`: the linear map, for an output of rank `m`;
/// - `(n,)`: its diagonal, which SciPy evaluates as `(o + offset / matrix) * matrix`;
/// - `(n + 1, n + 1)` or `(n, n + 1)`: a homogeneous transform whose last column replaces
///   `offset`. The bottom row of the square form must be `[0, ..., 0, 1]`.
///
/// `offset` has one value per input axis and is ignored for a homogeneous matrix. `order`
/// and `mode` are as in [`map_coordinates`].
///
/// # Errors
///
/// [`Error::InvalidInput`] for another order, an empty `output_shape`, a 0-d input, a
/// matrix or offset of the wrong shape, a diagonal matrix with an output rank different
/// from the input rank, an empty input in [`ExtendMode::Nearest`], or a tap count
/// that overflows `usize`. [`Error::Memory`] if the coefficient grid or output exceeds its limit.
pub fn affine_transform<T, O>(
    input: ArrayViewD<'_, T>,
    matrix: ArrayViewD<'_, f64>,
    offset: &[f64],
    output_shape: &[usize],
    order: usize,
    mode: ExtendMode,
    cval: f64,
) -> Result<ArrayD<O>>
where
    T: AsPrimitive<f64> + Send + Sync,
    O: OutputElement,
{
    affine_transform_with_prefilter(input, matrix, offset, output_shape, order, mode, cval, true)
}

/// Like [`affine_transform`], with explicit control of the cubic spline prefilter.
/// Pass `false` to sample coefficients directly. Orders 0 and 1 ignore this flag.
#[allow(clippy::too_many_arguments)]
pub fn affine_transform_with_prefilter<T, O>(
    input: ArrayViewD<'_, T>,
    matrix: ArrayViewD<'_, f64>,
    offset: &[f64],
    output_shape: &[usize],
    order: usize,
    mode: ExtendMode,
    cval: f64,
    prefilter: bool,
) -> Result<ArrayD<O>>
where
    T: AsPrimitive<f64> + Send + Sync,
    O: OutputElement,
{
    let rank = input.ndim();
    if rank < 1 || output_shape.is_empty() {
        return Err(invalid("input and output rank must be > 0"));
    }
    let transform = parse_matrix(matrix, offset, rank, output_shape.len())?;
    let points = element_count(output_shape)?;
    let input = input.as_standard_layout();
    let grid = Grid::new(
        contiguous(&input),
        input.shape(),
        order,
        prefilter,
        mode,
        cval,
        points,
    )?;
    let rows = RowIndex::new(output_shape);
    match transform {
        Transform::Matrix(map) => fill(output_shape, &Affine { grid, map, rows }),
        Transform::Diagonal(map) => fill(output_shape, &Affine { grid, map, rows }),
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidInput(message.into())
}

fn element_count(shape: &[usize]) -> Result<usize> {
    shape
        .iter()
        .try_fold(1usize, |count, &len| count.checked_mul(len))
        .ok_or_else(|| Error::Memory(format!("output shape {shape:?} is too large")))
}

fn contiguous<A, S: Data<Elem = A>>(array: &ArrayBase<S, IxDyn>) -> &[A] {
    array
        .as_slice()
        .expect("a standard-layout array is contiguous")
}

/// The input, in C order, with the boundary rules of one call.
struct Grid<'a, T> {
    data: &'a [T],
    shape: Vec<usize>,
    strides: Vec<usize>,
    /// `n - 1` per axis, as SciPy compares it: an integer converted to `f64`.
    last: Vec<f64>,
    order: usize,
    coefficients: Option<Vec<f64>>,
    pad: f64,
    mode: ExtendMode,
    cval: f64,
}

/// The input samples on one axis for one point: offsets of the taps at `floor(x)` and
/// `floor(x) + 1` (order 1) or at the rounded position (order 0, `lo` only), and their
/// order-1 weights.
#[derive(Clone, Copy, Debug, Default)]
struct Tap {
    lo: usize,
    hi: usize,
    w_lo: f64,
    w_hi: f64,
}

impl<'a, T: AsPrimitive<f64> + Sync> Grid<'a, T> {
    fn new(
        data: &'a [T],
        shape: &[usize],
        order: usize,
        prefilter: bool,
        mode: ExtendMode,
        cval: f64,
        points: usize,
    ) -> Result<Self> {
        if !matches!(order, 0 | 1 | 3) {
            return Err(invalid(format!("order must be 0, 1 or 3, got {order}")));
        }
        if (order + 1).checked_pow(shape.len() as u32).is_none() {
            return Err(invalid(format!(
                "order {order} has too many taps for {} axes",
                shape.len()
            )));
        }
        if mode == ExtendMode::Nearest && data.is_empty() && points > 0 {
            return Err(invalid("mode 'nearest' cannot sample an empty input"));
        }
        let filter = order == 3 && prefilter && !data.is_empty() && points > 0;
        let pad = if filter && mode == ExtendMode::Nearest {
            cubic::EDGE
        } else {
            0
        };
        let (coefficients, shape) = if filter {
            let (values, dims) = cubic::coefficients(data, shape, mode, pad)?;
            (Some(values), dims)
        } else {
            (None, shape.to_vec())
        };
        let mut strides = vec![1usize; shape.len()];
        for axis in (0..shape.len().saturating_sub(1)).rev() {
            strides[axis] = strides[axis + 1] * shape[axis + 1];
        }
        Ok(Self {
            data,
            strides,
            last: shape.iter().map(|&len| (len as i64 - 1) as f64).collect(),
            shape,
            order,
            coefficients,
            pad: pad as f64,
            mode,
            cval,
        })
    }

    /// Interpolate at the point whose coordinate along axis `a` is `coordinate(a)`.
    /// `taps` has one entry per axis and is scratch space.
    #[inline(always)]
    fn evaluate(&self, taps: &mut [Tap], coordinate: impl Fn(usize) -> f64) -> f64 {
        if self.order == 3 {
            return self.cubic_at(coordinate);
        }
        for (axis, tap) in taps.iter_mut().enumerate() {
            match self.locate(axis, coordinate(axis)) {
                Some(found) => *tap = found,
                None => return self.cval,
            }
        }
        if self.order == 0 {
            let index: usize = taps.iter().map(|tap| tap.lo).sum();
            // SciPy accumulates from 0.0, which also turns a -0.0 sample into 0.0.
            return 0.0 + self.data[index].as_();
        }
        let rank = taps.len();
        let mut total = 0.0;
        for corner in 0..1usize << rank {
            let high = |axis: usize| (corner >> (rank - 1 - axis)) & 1 == 1;
            let mut index = 0;
            for (axis, tap) in taps.iter().enumerate() {
                index += if high(axis) { tap.hi } else { tap.lo };
            }
            let mut coefficient: f64 = self.data[index].as_();
            for (axis, tap) in taps.iter().enumerate() {
                coefficient *= if high(axis) { tap.w_hi } else { tap.w_lo };
            }
            total += coefficient;
        }
        total
    }

    // Evaluate in C order with the last axis varying fastest. Multiplying the
    // sample by one weight at a time preserves SciPy's rounding at half-integers.
    fn cubic_at(&self, coordinate: impl Fn(usize) -> f64) -> f64 {
        let rank = self.shape.len();
        let mut stack = [([0usize; 4], [0.; 4]); 3];
        let mut heap;
        let taps = if rank <= 3 {
            &mut stack[..rank]
        } else {
            heap = vec![stack[0]; rank];
            &mut heap[..]
        };
        for (axis, (indices, weights)) in taps.iter_mut().enumerate() {
            let x = coordinate(axis) + self.pad;
            if self.mode == ExtendMode::Constant && !(x >= 0. && x <= self.last[axis]) {
                return self.cval;
            }
            let floor = x.floor();
            *weights = cubic::weights(x - floor);
            for (i, index) in indices.iter_mut().enumerate() {
                let pos = (floor as i64).wrapping_add(i as i64 - 1);
                *index = self.index(axis, pos) * self.strides[axis];
            }
        }
        let mut total = 0.;
        for point in 0..1usize << (2 * rank) {
            let digit = |axis: usize| (point >> (2 * (rank - 1 - axis))) & 3;
            let mut idx = 0;
            for (axis, (indices, _)) in taps.iter().enumerate() {
                idx += indices[digit(axis)];
            }
            let mut value = match &self.coefficients {
                Some(data) => data[idx],
                None => self.data[idx].as_(),
            };
            for (axis, (_, weights)) in taps.iter().enumerate() {
                value *= weights[digit(axis)];
            }
            total += value;
        }
        total
    }

    /// The taps along `axis` for coordinate `x`, or `None` when 'constant' mode puts the
    /// point outside the input.
    #[inline(always)]
    fn locate(&self, axis: usize, x: f64) -> Option<Tap> {
        // Written so that NaN is outside, as in SciPy.
        if self.mode == ExtendMode::Constant && !(x >= 0.0 && x <= self.last[axis]) {
            return None;
        }
        let stride = self.strides[axis];
        if self.order == 1 {
            let floor = x.floor();
            let start = floor as i64;
            let w_lo = 1.0 - (x - floor);
            Some(Tap {
                lo: self.index(axis, start) * stride,
                // SciPy's `start + 1` wraps for coordinates beyond the i64 range.
                hi: self.index(axis, start.wrapping_add(1)) * stride,
                w_lo,
                w_hi: 1.0 - w_lo,
            })
        } else {
            let start = (x + 0.5).floor() as i64;
            Some(Tap {
                lo: self.index(axis, start) * stride,
                ..Tap::default()
            })
        }
    }

    /// Map a tap index into the input: 'nearest' clamps it, and 'constant' mirrors it
    /// (SciPy's spline boundary for that mode).
    #[inline(always)]
    fn index(&self, axis: usize, index: i64) -> usize {
        let len = self.shape[axis];
        match usize::try_from(index) {
            Ok(inside) if inside < len => inside,
            _ => match self.mode {
                ExtendMode::Nearest if index < 0 => 0,
                ExtendMode::Nearest => len - 1,
                ExtendMode::Constant => mirror(index, len),
            },
        }
    }
}

/// SciPy's `map_coordinate` with `NI_EXTEND_MIRROR` for an integer index.
fn mirror(index: i64, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let len = len as i64;
    let period = 2 * len - 2;
    let folded = index % period;
    let mapped = if index < 0 {
        if folded <= 1 - len {
            folded + period
        } else {
            -folded
        }
    } else if folded >= len {
        period - folded
    } else {
        folded
    };
    mapped as usize
}

/// Output values per parallel task. Each task converts its values to the output type
/// from a stack buffer, so the sampling code is compiled once per input type.
const CHUNK: usize = 1024;

/// Computes output values `first..first + values.len()`, in C order.
trait Sample: Sync {
    fn sample(&self, first: usize, values: &mut [f64]);
}

fn fill<O: OutputElement>(shape: &[usize], plan: &dyn Sample) -> Result<ArrayD<O>> {
    let count = element_count(shape)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(count)
        .map_err(|_| Error::Memory(format!("cannot allocate an output of shape {shape:?}")))?;
    output.resize(count, O::default());
    output
        .par_chunks_mut(CHUNK)
        .enumerate()
        .for_each(|(chunk, slots)| {
            let mut buffer = [0.0; CHUNK];
            let values = &mut buffer[..slots.len()];
            plan.sample(chunk * CHUNK, values);
            for (slot, &value) in slots.iter_mut().zip(values.iter()) {
                *slot = O::from_interpolated(value);
            }
        });
    ArrayD::from_shape_vec(IxDyn(shape), output).map_err(|error| invalid(error.to_string()))
}

/// Run `$run` with `$taps` bound to per-axis scratch, on the stack for ranks 1 to 3 so
/// that the per-axis and per-corner loops unroll.
macro_rules! with_taps {
    ($rank:expr, $taps:ident => $run:expr) => {
        match $rank {
            1 => {
                let $taps = &mut [Tap::default(); 1];
                $run
            }
            2 => {
                let $taps = &mut [Tap::default(); 2];
                $run
            }
            3 => {
                let $taps = &mut [Tap::default(); 3];
                $run
            }
            rank => {
                let $taps = &mut vec![Tap::default(); rank][..];
                $run
            }
        }
    };
}

/// `map_coordinates`: the coordinate of point `p` along axis `a` is at `a * points + p`.
struct Coordinates<'a, T> {
    grid: Grid<'a, T>,
    coordinates: &'a [f64],
    points: usize,
}

impl<T: AsPrimitive<f64> + Sync> Coordinates<'_, T> {
    #[inline(always)]
    fn run(&self, first: usize, values: &mut [f64], taps: &mut [Tap]) {
        for (point, value) in (first..).zip(values.iter_mut()) {
            *value = self
                .grid
                .evaluate(taps, |axis| self.coordinates[axis * self.points + point]);
        }
    }
}

impl<T: AsPrimitive<f64> + Sync> Sample for Coordinates<'_, T> {
    fn sample(&self, first: usize, values: &mut [f64]) {
        with_taps!(self.grid.shape.len(), taps => self.run(first, values, taps))
    }
}

/// Decomposes a C-order output row (fixed indices on all axes but the last) into its
/// index along each leading axis.
struct RowIndex {
    shape: Vec<usize>,
    /// Rows spanned by one step along each leading axis.
    steps: Vec<usize>,
}

impl RowIndex {
    fn new(shape: &[usize]) -> Self {
        let leading = shape.len() - 1;
        let mut steps = vec![1usize; leading];
        for axis in (0..leading.saturating_sub(1)).rev() {
            steps[axis] = steps[axis + 1] * shape[axis + 1];
        }
        Self {
            shape: shape.to_vec(),
            steps,
        }
    }

    fn row_len(&self) -> usize {
        self.shape[self.shape.len() - 1]
    }

    /// Index of row `row` along leading output axis `axis`.
    fn index(&self, row: usize, axis: usize) -> f64 {
        ((row / self.steps[axis]) % self.shape[axis]) as f64
    }
}

/// An output-to-input coordinate map, evaluated once per output row for the leading
/// output axes and once per point for the last output axis. Splitting it this way
/// performs the same operations as evaluating each point from scratch.
trait AffineMap: Sync {
    /// Store in `base` what row `row` contributes to each input coordinate.
    fn row(&self, rows: &RowIndex, row: usize, base: &mut [f64]);
    /// The input coordinate along `axis` at column `column` of a row with `base`.
    fn coordinate(&self, base: &[f64], column: f64, axis: usize) -> f64;
}

/// `NI_GeometricTransform` with a matrix: `offset[a] + o[k] * matrix[a, k]` accumulated
/// over output axes `k` in order.
struct MatrixMap {
    /// Entries of the leading output axes' columns, row-major by input axis.
    leading: Vec<f64>,
    /// The column of the last output axis.
    last: Vec<f64>,
    offset: Vec<f64>,
}

/// One `tmp += o * m` step of SciPy's affine coordinate loop, rounded as SciPy rounds it.
#[inline(always)]
fn multiply_add(o: f64, m: f64, accumulator: f64) -> f64 {
    fmadd(o, m, accumulator)
}

impl AffineMap for MatrixMap {
    fn row(&self, rows: &RowIndex, row: usize, base: &mut [f64]) {
        let leading = rows.steps.len();
        for (axis, value) in base.iter_mut().enumerate() {
            let mut coordinate = self.offset[axis];
            for k in 0..leading {
                coordinate = multiply_add(
                    rows.index(row, k),
                    self.leading[axis * leading + k],
                    coordinate,
                );
            }
            *value = coordinate;
        }
    }

    #[inline(always)]
    fn coordinate(&self, base: &[f64], column: f64, axis: usize) -> f64 {
        multiply_add(column, self.last[axis], base[axis])
    }
}

/// `NI_ZoomShift`: `(o[a] + shift[a]) * zoom[a]`, with `shift = offset / zoom`.
struct DiagonalMap {
    zoom: Vec<f64>,
    shift: Vec<f64>,
}

impl AffineMap for DiagonalMap {
    fn row(&self, rows: &RowIndex, row: usize, base: &mut [f64]) {
        for axis in 0..rows.steps.len() {
            base[axis] = (rows.index(row, axis) + self.shift[axis]) * self.zoom[axis];
        }
    }

    #[inline(always)]
    fn coordinate(&self, base: &[f64], column: f64, axis: usize) -> f64 {
        if axis + 1 == base.len() {
            (column + self.shift[axis]) * self.zoom[axis]
        } else {
            base[axis]
        }
    }
}

enum Transform {
    Matrix(MatrixMap),
    Diagonal(DiagonalMap),
}

/// Read `matrix` and `offset` as SciPy does for an input of rank `rank`.
fn parse_matrix(
    matrix: ArrayViewD<'_, f64>,
    offset: &[f64],
    rank: usize,
    output_rank: usize,
) -> Result<Transform> {
    if !(1..=2).contains(&matrix.ndim()) || matrix.len_of(Axis(0)) < 1 {
        return Err(invalid("no proper affine matrix provided"));
    }
    let per_axis_offset = || {
        if offset.len() == rank {
            Ok(offset.to_vec())
        } else {
            Err(invalid(format!(
                "offset must be a scalar or have {rank} values, got {}",
                offset.len()
            )))
        }
    };
    let Ok(matrix) = matrix.view().into_dimensionality::<Ix2>() else {
        if matrix.len() != rank {
            return Err(invalid("affine matrix has wrong number of rows"));
        }
        if output_rank != rank {
            return Err(invalid(format!(
                "a diagonal affine matrix needs an output of rank {rank}, got {output_rank}"
            )));
        }
        let zoom: Vec<f64> = matrix.iter().copied().collect();
        let shift = per_axis_offset()?
            .iter()
            .zip(&zoom)
            .map(|(&offset, &zoom)| offset / zoom)
            .collect();
        return Ok(Transform::Diagonal(DiagonalMap { zoom, shift }));
    };
    let (rows, columns) = matrix.dim();
    let homogeneous = columns == rank + 1 && (rows == rank || rows == rank + 1);
    let (linear, offset) = if homogeneous {
        if rows == rank + 1 {
            let expected = (0..=rank).map(|k| if k == rank { 1.0 } else { 0.0 });
            if !matrix.row(rank).iter().copied().eq(expected) {
                return Err(invalid(format!(
                    "expected a homogeneous transformation matrix with shape {:?} for an \
                     image of rank {rank}, but its bottom row is not [0, ..., 0, 1]",
                    matrix.dim()
                )));
            }
        }
        let offset = matrix.column(rank).iter().take(rank).copied().collect();
        (matrix.slice_move(s![..rank, ..rank]), offset)
    } else {
        (matrix, per_axis_offset()?)
    };
    if linear.nrows() != rank {
        return Err(invalid("affine matrix has wrong number of rows"));
    }
    if linear.ncols() != output_rank {
        return Err(invalid("affine matrix has wrong number of columns"));
    }
    let leading = linear
        .rows()
        .into_iter()
        .flat_map(|row| row.into_iter().take(output_rank - 1).copied())
        .collect();
    let last = linear.column(output_rank - 1).to_vec();
    Ok(Transform::Matrix(MatrixMap {
        leading,
        last,
        offset,
    }))
}

/// `affine_transform`: the output grid in C order, mapped through `map`.
struct Affine<'a, T, M> {
    grid: Grid<'a, T>,
    map: M,
    rows: RowIndex,
}

impl<T: AsPrimitive<f64> + Sync, M: AffineMap> Affine<'_, T, M> {
    #[inline(always)]
    fn run(&self, first: usize, values: &mut [f64], taps: &mut [Tap], base: &mut [f64]) {
        let row_len = self.rows.row_len();
        let (mut row, mut column) = (first / row_len, first % row_len);
        self.map.row(&self.rows, row, base);
        for value in values.iter_mut() {
            if column == row_len {
                row += 1;
                column = 0;
                self.map.row(&self.rows, row, base);
            }
            let at = column as f64;
            *value = self
                .grid
                .evaluate(taps, |axis| self.map.coordinate(base, at, axis));
            column += 1;
        }
    }
}

impl<T: AsPrimitive<f64> + Sync, M: AffineMap> Sample for Affine<'_, T, M> {
    fn sample(&self, first: usize, values: &mut [f64]) {
        let rank = self.grid.shape.len();
        with_taps!(rank, taps => {
            let base = &mut vec![0.0; rank][..];
            self.run(first, values, taps, base)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::ndimage::interpolation::*;
    use ndarray::arr1;

    fn sample_1d(values: &[f64], at: &[f64], order: usize, mode: ExtendMode) -> Vec<f64> {
        let input = arr1(values).into_dyn();
        let coordinates = arr1(at).insert_axis(Axis(0)).into_dyn();
        let output: ArrayD<f64> =
            map_coordinates(input.view(), coordinates.view(), order, mode, -7.0).unwrap();
        output.into_iter().collect()
    }

    #[test]
    fn constant_mode_rejects_points_just_outside_while_nearest_clamps() {
        let values = [10.0, 20.0, 30.0];
        let at = [-1e-9, 0.0, 2.0, 2.0 + 1e-9, -0.25, 2.25];
        assert_eq!(
            sample_1d(&values, &at, 1, ExtendMode::Constant),
            [-7.0, 10.0, 30.0, -7.0, -7.0, -7.0]
        );
        assert_eq!(
            sample_1d(&values, &[0.0, 2.0, -0.25, 2.25], 1, ExtendMode::Nearest),
            [10.0, 30.0, 10.0, 30.0]
        );
        // Order 0 rounds halves up, but 'constant' rejects -0.5 before rounding.
        assert_eq!(
            sample_1d(&values, &[-0.5, 0.5, 1.5], 0, ExtendMode::Constant),
            [-7.0, 20.0, 30.0]
        );
    }

    #[test]
    fn cubic_reconstructs_samples_and_respects_prefilter() {
        let values = [2., 4., 1., -3.];
        for mode in [ExtendMode::Constant, ExtendMode::Nearest] {
            let result = sample_1d(&values, &[0., 1., 2., 3.], 3, mode);
            for (actual, expected) in result.iter().zip(values) {
                assert!((actual - expected).abs() < 1e-12);
            }
        }
        let input = arr1(&values).into_dyn();
        let coords = arr1(&[0., 1., -0.1]).insert_axis(Axis(0)).into_dyn();
        let raw: ArrayD<f64> = map_coordinates_with_prefilter(
            input.view(),
            coords.view(),
            3,
            ExtendMode::Constant,
            -7.,
            false,
        )
        .unwrap();
        assert!((raw[0] - 16. / 6.).abs() < 1e-12);
        assert!((raw[1] - 19. / 6.).abs() < 1e-12);
        assert_eq!(raw[2], -7.);
    }

    #[test]
    fn zero_weight_tap_at_the_last_sample_reads_the_mirrored_neighbor() {
        let values = [1.0, f64::NAN, 3.0];
        assert!(sample_1d(&values, &[2.0], 1, ExtendMode::Constant)[0].is_nan());
        assert_eq!(sample_1d(&values, &[2.0], 1, ExtendMode::Nearest), [3.0]);
        assert_eq!(mirror(3, 3), 1);
        assert_eq!(mirror(2, 2), 0);
        assert_eq!(mirror(1, 1), 0);
    }

    #[test]
    fn integer_outputs_round_half_away_from_zero_and_saturate() {
        assert_eq!(i16::from_interpolated(2.5), 3);
        assert_eq!(i16::from_interpolated(-2.5), -3);
        assert_eq!(i16::from_interpolated(0.5_f64.next_down()), 1);
        assert_eq!(i16::from_interpolated(1e9), i16::MAX);
        assert_eq!(i16::from_interpolated(f64::NAN), 0);
        assert_eq!(u8::from_interpolated(-3.0), 0);
        assert_eq!(u8::from_interpolated(254.5), 255);
        assert_eq!(u8::from_interpolated(f64::NAN), 0);
    }
}
