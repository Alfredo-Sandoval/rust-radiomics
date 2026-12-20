//! Cubic B-spline coefficients for ndimage. The gain, initial conditions and
//! rounding follow SciPy's ni_splines.c, independently of the ITK resampler.

use crate::ndimage::filters::{fmadd, par_tiles};
use crate::ndimage::interpolation::ExtendMode;
use crate::numerics::runtime::retained_budget;
use crate::numerics::spline::POLE;
use crate::{Error, Result};
use ndarray::{ArrayViewMut1, ArrayViewMut3};
use num_traits::AsPrimitive;
use rayon::prelude::*;

/// SciPy extends the nearest edge before filtering and shifts the sampling
/// coordinates by the same amount. Constant mode has exact mirror conditions.
pub(super) const EDGE: usize = 12;

pub(super) fn coefficients<T: AsPrimitive<f64> + Sync>(
    input: &[T],
    shape: &[usize],
    mode: ExtendMode,
    pad: usize,
) -> Result<(Vec<f64>, Vec<usize>)> {
    let dims: Vec<_> = shape.iter().map(|&length| length + 2 * pad).collect();
    let size = dims
        .iter()
        .try_fold(1usize, |n, &d| n.checked_mul(d))
        .filter(|&n| n <= retained_budget() / size_of::<f64>())
        .ok_or_else(|| {
            Error::Memory(format!(
                "cubic coefficient grid {dims:?} exceeds the memory budget"
            ))
        })?;
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Error::Memory(format!("cannot allocate cubic coefficient grid {dims:?}")))?;
    if pad == 0 {
        data.extend(input.iter().map(|&x| x.as_()));
    } else {
        data.resize(size, 0.);
        let last = dims.len() - 1;
        let width = shape[last];
        data.par_chunks_mut(dims[last])
            .enumerate()
            .for_each(|(row, line)| {
                let mut source = 0;
                let mut stride = width;
                let mut index = row;
                for axis in (0..last).rev() {
                    let coord = (index % dims[axis])
                        .saturating_sub(pad)
                        .min(shape[axis] - 1);
                    source += coord * stride;
                    stride *= shape[axis];
                    index /= dims[axis];
                }
                line[..pad].fill(input[source].as_());
                for (slot, &v) in line[pad..pad + width].iter_mut().zip(&input[source..]) {
                    *slot = v.as_();
                }
                line[pad + width..].fill(input[source + width - 1].as_());
            });
    }
    let mut outer = 1;
    for &n in &dims {
        let inner = size / (outer * n);
        if n > 1 {
            let view = ArrayViewMut3::from_shape((outer, n, inner), &mut data)
                .expect("the contiguous coefficient grid retains its size");
            let reflect = mode == ExtendMode::Nearest;
            let power = POLE.powf(if reflect { n as f64 } else { (n - 1) as f64 });
            par_tiles(view, 128, &|_, _, mut tile| {
                for column in tile.columns_mut() {
                    filter_line(column, reflect, power);
                }
            });
        }
        outer *= n;
    }
    Ok((data, dims))
}

// Scale first, then initialize and run each recursive pass. Nearest uses
// half-sample reflection at the padded ends, constant uses whole-sample
// reflection at the unpadded ends.
fn filter_line(mut column: ArrayViewMut1<'_, f64>, reflect: bool, power: f64) {
    let n = column.len();
    let z = POLE;
    let gain = (1. - z) * (1. - 1. / z);
    column.mapv_inplace(|v| v * gain);
    let mut sum = fmadd(power, column[n - 1], column[0]);
    let mut weight = z;
    for i in 1..if reflect { n } else { n - 1 } {
        let pair = fmadd(power, column[n - 1 - i], column[i]);
        sum = fmadd(weight, pair, sum);
        weight *= z;
    }
    let denominator = fmadd(-power, power, 1.);
    column[0] = if reflect {
        column[0] + sum * z / denominator
    } else {
        sum / denominator
    };
    for i in 1..n {
        column[i] = fmadd(z, column[i - 1], column[i]);
    }
    column[n - 1] = if reflect {
        column[n - 1] * (z / (z - 1.))
    } else {
        fmadd(z, column[n - 2], column[n - 1]) * z / fmadd(z, z, -1.)
    };
    for i in (0..n - 1).rev() {
        column[i] = z * (column[i + 1] - column[i]);
    }
}

pub(super) fn weights(x: f64) -> [f64; 4] {
    let center = |t: f64| fmadd(t * t * (t - 2.), 3., 4.) / 6.;
    let y = 1. - x;
    let a = y * y * y / 6.;
    let b = center(x);
    let c = center(y);
    [a, b, c, 1. - a - b - c]
}
