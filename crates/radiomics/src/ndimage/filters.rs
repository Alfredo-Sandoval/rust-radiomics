//! One-dimensional filters: `gaussian_filter1d`, computed as SciPy's `correlate1d`.
//!
//! SciPy builds Gaussian weights in Python with NumPy's `exp` and pairwise `sum`, so the
//! caller passes the weights in. [`correlate1d`] applies them as SciPy's `NI_Correlate1D`
//! does: each line is read into `double` samples, extended past both ends by the boundary
//! mode, correlated in the same accumulation order and converted to the output type.

use crate::{Error, Result};
use ndarray::{ArrayD, ArrayViewD, ArrayViewMut2, ArrayViewMut3, Axis, IxDyn};
use rayon::prelude::*;

/// Output samples computed together; the inner loops run across them.
const LANES: usize = 8;

/// `a * b + c` rounded as SciPy's compiled C rounds it. SciPy's macOS arm64 wheels are built
/// with Apple clang, which contracts a multiply and an add in one C expression into a fused
/// multiply-add; its Linux wheels are built with GCC in ISO C mode, which does not. SciPy
/// 1.18.1's `_nd_image` has 108 fused instructions on macOS arm64 and none on Linux aarch64
/// or x86-64.
#[inline(always)]
pub(super) fn fmadd(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// Run `f(outer, first, tile)` in parallel on the tiles of a row-major
/// `(outer, length, inner)` view. A tile holds the `length` rows of one outer index
/// restricted to at most `columns` consecutive inner positions; `first` is the inner
/// position of its first column, a multiple of `columns`.
pub(super) fn par_tiles<T: Send>(
    view: ArrayViewMut3<'_, T>,
    columns: usize,
    f: &(impl Fn(usize, usize, ArrayViewMut2<'_, T>) + Sync),
) {
    split_tiles(view, 0, 0, columns, f);
}

fn split_tiles<T: Send>(
    view: ArrayViewMut3<'_, T>,
    outer: usize,
    first: usize,
    columns: usize,
    f: &(impl Fn(usize, usize, ArrayViewMut2<'_, T>) + Sync),
) {
    let (outers, _, inner) = view.dim();
    if outers > 1 {
        let (head, tail) = view.split_at(Axis(0), outers / 2);
        rayon::join(
            || split_tiles(head, outer, first, columns, f),
            || split_tiles(tail, outer + outers / 2, first, columns, f),
        );
    } else if inner > columns {
        let middle = inner.div_ceil(columns) / 2 * columns;
        let (head, tail) = view.split_at(Axis(2), middle);
        rayon::join(
            || split_tiles(head, outer, first, columns, f),
            || split_tiles(tail, outer, first + middle, columns, f),
        );
    } else if outers == 1 && inner > 0 {
        f(outer, first, view.index_axis_move(Axis(0), 0));
    }
}

/// Boundary extension of `scipy.ndimage` filters, from SciPy's `NI_ExtendLine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendMode {
    /// `aaaa|abcd|dddd`: `'nearest'`.
    Nearest,
    /// `abcd|abcd|abcd`: `'wrap'` and `'grid-wrap'`.
    Wrap,
    /// `dcba|abcd|dcba`: `'reflect'` and `'grid-mirror'`.
    Reflect,
    /// `dcb|abcd|cba`: `'mirror'`; a single sample extends as `'nearest'`.
    Mirror,
    /// `kkkk|abcd|kkkk` with `k = cval`: `'constant'` and `'grid-constant'`.
    Constant,
}

impl ExtendMode {
    /// The mode `scipy.ndimage.correlate1d` selects for `name`, or `None` for a name it
    /// rejects.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "nearest" => Self::Nearest,
            "wrap" | "grid-wrap" => Self::Wrap,
            "reflect" | "grid-mirror" => Self::Reflect,
            "mirror" => Self::Mirror,
            "constant" | "grid-constant" => Self::Constant,
            _ => return None,
        })
    }

    /// The sample of a `length`-sample line that SciPy places at `position`, which may lie
    /// past either end, or `None` where it places `cval`. SciPy extends a line by copying
    /// samples outward one at a time, so long extensions repeat with these periods.
    fn source(self, position: isize, length: usize) -> Option<usize> {
        let n = length as isize;
        if (0..n).contains(&position) {
            return Some(position as usize);
        }
        let fold = |period: isize, last: isize| {
            let m = position.rem_euclid(period);
            (if m < n { m } else { last - m }) as usize
        };
        match self {
            Self::Nearest => Some(if position < 0 { 0 } else { length - 1 }),
            Self::Wrap => Some(position.rem_euclid(n) as usize),
            Self::Reflect => Some(fold(2 * n, 2 * n - 1)),
            Self::Mirror if length == 1 => Some(0),
            Self::Mirror => Some(fold(2 * n - 2, 2 * n - 2)),
            Self::Constant => None,
        }
    }
}

/// A NumPy element type that SciPy's filters read and write through `double` samples.
pub trait LineElement: Copy + Send + Sync {
    /// The value converted to `double`, as C converts it.
    fn to_f64(self) -> f64;
    /// `value` stored into this type as SciPy's macOS arm64 build stores it: rounded to nearest
    /// for `float`; truncated toward zero for integers, saturating at the type's range for
    /// 32- and 64-bit integers, and saturating at the 32-bit range and then keeping the low
    /// bits for 8- and 16-bit integers (`fcvtzs` followed by a narrow store).
    fn from_f64(value: f64) -> Self;
}

macro_rules! line_element {
    ($($t:ty: |$x:ident| $to:expr, |$v:ident| $from:expr;)*) => {$(
        impl LineElement for $t {
            #[inline(always)]
            fn to_f64(self) -> f64 {
                let $x = self;
                $to
            }
            #[inline(always)]
            fn from_f64($v: f64) -> Self {
                $from
            }
        }
    )*};
}

line_element! {
    u8: |x| f64::from(x), |v| v as i32 as u8;
    i8: |x| f64::from(x), |v| v as i32 as i8;
    u16: |x| f64::from(x), |v| v as i32 as u16;
    i16: |x| f64::from(x), |v| v as i32 as i16;
    u32: |x| f64::from(x), |v| v as u32;
    i32: |x| f64::from(x), |v| v as i32;
    u64: |x| x as f64, |v| v as u64;
    i64: |x| x as f64, |v| v as i64;
    f32: |x| f64::from(x), |v| v as f32;
    f64: |x| x, |v| v;
}

/// How `NI_Correlate1D` combines the taps of a kernel.
#[derive(Clone, Copy)]
enum Symmetry {
    /// Odd length with `w[c + i] == w[c - i]` to within `DBL_EPSILON`: paired samples are
    /// added and multiplied by the left weight.
    Even,
    /// Odd length with `w[c + i] == -w[c - i]` to within `DBL_EPSILON`: paired samples
    /// are subtracted.
    Odd,
    /// Every tap separately.
    None,
}

/// A correlation kernel with SciPy's evaluation plan.
struct Taps<'a> {
    weights: &'a [f64],
    /// Samples before the center, `len / 2`.
    before: usize,
    symmetry: Symmetry,
    /// Leading pairs of a symmetric kernel that SciPy's macOS arm64 build multiplies and adds
    /// with separate roundings: with at least ten pairs it vectorizes them in groups of
    /// eight (products rounded, then added in order) and fuses only the remaining pairs.
    unfused: usize,
}

impl<'a> Taps<'a> {
    // `!(x > EPSILON)` keeps SciPy's `fabs(...) > DBL_EPSILON` test, under which NaN
    // pairs count as symmetric.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn new(weights: &'a [f64]) -> Self {
        let before = weights.len() / 2;
        let mut symmetry = Symmetry::None;
        if weights.len() % 2 == 1 {
            let pairs = || (1..=before).map(|i| (weights[before + i], weights[before - i]));
            if pairs().all(|(right, left)| !((right - left).abs() > f64::EPSILON)) {
                symmetry = Symmetry::Even;
            } else if pairs().all(|(right, left)| !((right + left).abs() > f64::EPSILON)) {
                symmetry = Symmetry::Odd;
            }
        }
        let unfused = if before >= 10 { before & !7 } else { 0 };
        Self {
            weights,
            before,
            symmetry,
            unfused,
        }
    }

    /// Samples the kernel reads past each end of a line.
    fn extension(&self) -> (usize, usize) {
        (self.before, self.weights.len() - self.before - 1)
    }

    /// The correlation at extended row `base + before` for every lane, where `row(r)` is
    /// extended row `r`. Each lane follows SciPy's operation order for one output sample.
    #[inline(always)]
    fn apply(&self, row: impl Fn(usize) -> [f64; LANES], base: usize) -> [f64; LANES] {
        match self.symmetry {
            Symmetry::Even => self.paired::<true>(row, base),
            Symmetry::Odd => self.paired::<false>(row, base),
            Symmetry::None => {
                let w = self.weights;
                let last = w.len() - 1;
                let end = row(base + last);
                let mut acc: [f64; LANES] = std::array::from_fn(|i| end[i] * w[last]);
                for (k, &weight) in w[..last].iter().enumerate() {
                    for (a, x) in acc.iter_mut().zip(row(base + k)) {
                        *a = fmadd(x, weight, *a);
                    }
                }
                acc
            }
        }
    }

    #[inline(always)]
    fn paired<const EVEN: bool>(
        &self,
        row: impl Fn(usize) -> [f64; LANES],
        base: usize,
    ) -> [f64; LANES] {
        let w = self.weights;
        let c = self.before;
        let pair = |k: usize| -> [f64; LANES] {
            let (left, right) = (row(base + k), row(base + 2 * c - k));
            std::array::from_fn(|i| {
                if EVEN {
                    left[i] + right[i]
                } else {
                    left[i] - right[i]
                }
            })
        };
        let center = row(base + c);
        let mut acc: [f64; LANES] = std::array::from_fn(|i| center[i] * w[c]);
        for (k, &weight) in w[..self.unfused].iter().enumerate() {
            for (a, x) in acc.iter_mut().zip(pair(k)) {
                *a += x * weight;
            }
        }
        for (k, &weight) in w[..c].iter().enumerate().skip(self.unfused) {
            for (a, x) in acc.iter_mut().zip(pair(k)) {
                *a = fmadd(x, weight, *a);
            }
        }
        acc
    }

    /// Correlate one extended line, `LANES` consecutive output samples at a time.
    #[inline(never)]
    fn line(&self, extended: &mut Vec<f64>, values: &mut [f64]) {
        // Padding read only by lanes past the end of the line.
        extended.resize(extended.len() + LANES, 0.0);
        for (block, chunk) in values.chunks_mut(LANES).enumerate() {
            let acc = self.apply(
                |r| {
                    extended[r..r + LANES]
                        .try_into()
                        .expect("the extended line is padded by LANES samples")
                },
                block * LANES,
            );
            for (value, a) in chunk.iter_mut().zip(acc) {
                *value = a;
            }
        }
    }

    /// Correlate `LANES` extended lines stored sample-major.
    #[inline(never)]
    fn tile(&self, extended: &[[f64; LANES]], values: &mut [[f64; LANES]]) {
        for (position, value) in values.iter_mut().enumerate() {
            *value = self.apply(|r| extended[r], position);
        }
    }
}

/// Correlate `input` with `weights` along `axis`, as `scipy.ndimage.correlate1d` with
/// `origin=0`; `gaussian_filter1d` is this correlation with reversed Gaussian weights.
///
/// Samples past the ends of each line follow `mode`, with `cval` for
/// [`ExtendMode::Constant`]. The output has the input's shape and element type `O`.
///
/// # Errors
/// [`Error::InvalidInput`] if `axis` is not an axis of `input` or `weights` is empty.
pub fn correlate1d<T: LineElement, O: LineElement>(
    input: ArrayViewD<'_, T>,
    weights: &[f64],
    axis: usize,
    mode: ExtendMode,
    cval: f64,
) -> Result<ArrayD<O>> {
    let shape = input.shape().to_vec();
    if axis >= shape.len() {
        return Err(Error::InvalidInput(format!(
            "axis {axis} is out of bounds for an array of dimension {}",
            shape.len()
        )));
    }
    if weights.is_empty() {
        return Err(Error::InvalidInput("no filter weights given".into()));
    }
    let total: usize = shape.iter().product();
    let mut output = vec![O::from_f64(0.0); total];
    if total > 0 {
        let input = input.as_standard_layout();
        let data = input.as_slice().expect("standard layout is contiguous");
        let length = shape[axis];
        let inner: usize = shape[axis + 1..].iter().product();
        let taps = Taps::new(weights);
        let (before, after) = taps.extension();
        let sources: Vec<Option<usize>> = (-(before as isize)..(length + after) as isize)
            .map(|position| mode.source(position, length))
            .collect();
        if inner == 1 {
            correlate_lines(data, &mut output, length, &taps, &sources, cval);
        } else {
            let outer = total / (length * inner);
            let view = ArrayViewMut3::from_shape((outer, length, inner), output.as_mut_slice())
                .expect("output holds outer * length * inner samples");
            correlate_columns(data, view, &taps, &sources, cval);
        }
    }
    Ok(ArrayD::from_shape_vec(IxDyn(&shape), output).expect("output matches the input shape"))
}

/// Correlate contiguous lines. Only the conversions depend on `T` and `O`; the
/// correlation itself runs on `double` samples in [`Taps::line`].
fn correlate_lines<T: LineElement, O: LineElement>(
    data: &[T],
    output: &mut [O],
    length: usize,
    taps: &Taps<'_>,
    sources: &[Option<usize>],
    cval: f64,
) {
    output
        .par_chunks_mut(length)
        .zip(data.par_chunks(length))
        .for_each_init(
            || (Vec::new(), vec![0.0; length]),
            |(extended, values), (out, line)| {
                extended.clear();
                extended.extend(
                    sources
                        .iter()
                        .map(|source| source.map_or(cval, |i| line[i].to_f64())),
                );
                taps.line(extended, values);
                for (o, &value) in out.iter_mut().zip(values.iter()) {
                    *o = O::from_f64(value);
                }
            },
        );
}

/// Correlate strided lines, `LANES` neighboring lines at a time, in [`Taps::tile`].
fn correlate_columns<T: LineElement, O: LineElement>(
    data: &[T],
    view: ArrayViewMut3<'_, O>,
    taps: &Taps<'_>,
    sources: &[Option<usize>],
    cval: f64,
) {
    let (_, length, inner) = view.dim();
    par_tiles(view, LANES, &|outer, first, mut tile| {
        let width = tile.ncols();
        let mut extended = vec![[cval; LANES]; sources.len()];
        for (row, source) in extended.iter_mut().zip(sources) {
            if let Some(i) = source {
                let samples = &data[(outer * length + i) * inner + first..][..width];
                for (lane, &value) in row.iter_mut().zip(samples) {
                    *lane = value.to_f64();
                }
            }
        }
        let mut values = vec![[0.0; LANES]; length];
        taps.tile(&extended, &mut values);
        for (mut out, lanes) in tile.rows_mut().into_iter().zip(&values) {
            for (o, &value) in out.iter_mut().zip(lanes) {
                *o = O::from_f64(value);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::ndimage::filters::*;

    fn line<T: Clone>(values: &[T]) -> ArrayD<T> {
        ArrayD::from_shape_vec(IxDyn(&[values.len()]), values.to_vec()).unwrap()
    }

    #[test]
    fn extension_modes_follow_scipy_patterns() {
        // The patterns in SciPy's `NI_ExtendLine` comments: `abcd` extended by eight samples.
        let expected = [
            (ExtendMode::Nearest, "aaaaaaaa|abcd|dddddddd"),
            (ExtendMode::Wrap, "abcdabcd|abcd|abcdabcd"),
            (ExtendMode::Reflect, "abcddcba|abcd|dcbaabcd"),
            (ExtendMode::Mirror, "cbabcdcb|abcd|cbabcdcb"),
            (ExtendMode::Constant, "kkkkkkkk|abcd|kkkkkkkk"),
        ];
        for (mode, pattern) in expected {
            let extended: String = (-8..12)
                .map(|q| {
                    mode.source(q, 4)
                        .map_or('k', |i| char::from(b'a' + i as u8))
                })
                .collect();
            assert_eq!(extended, pattern.replace('|', ""), "{mode:?}");
        }
        assert_eq!(ExtendMode::Mirror.source(-3, 1), Some(0));
    }

    #[test]
    fn symmetric_and_general_kernels_read_scipy_taps() {
        let input = line(&[1.0, 2.0, 4.0, 8.0, 16.0]);
        let out: ArrayD<f64> = correlate1d(
            input.view(),
            &[0.25, 0.5, 0.25],
            0,
            ExtendMode::Constant,
            0.0,
        )
        .unwrap();
        assert_eq!(out.as_slice().unwrap(), &[1.0, 2.25, 4.5, 9.0, 10.0]);
        // An even length centers the kernel on its second tap.
        let out: ArrayD<f64> =
            correlate1d(input.view(), &[1.0, 2.0], 0, ExtendMode::Nearest, 0.0).unwrap();
        assert_eq!(out.as_slice().unwrap(), &[3.0, 5.0, 10.0, 20.0, 40.0]);
    }

    #[test]
    fn integer_outputs_truncate_like_scipy() {
        let input = line(&[10u8, 11, 250]);
        let out: ArrayD<u8> =
            correlate1d(input.view(), &[0.5, 0.0, 0.5], 0, ExtendMode::Wrap, 0.0).unwrap();
        assert_eq!(out.as_slice().unwrap(), &[130, 130, 10]);
        assert_eq!(u8::from_f64(300.7), 44);
        assert_eq!(i16::from_f64(-40000.0), 25536);
    }
}
