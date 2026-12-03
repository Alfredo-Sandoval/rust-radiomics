//! Python bindings for `radiomics::ndimage::filters`.
use crate::ndimage::{borrow, with_view};
use crate::{invalid, map_error};
use numpy::ndarray::ArrayViewD;
use numpy::{PyArray, PyArrayDescr, PyArrayDescrMethods, PyReadonlyArray1};
use pyo3::prelude::*;
use radiomics::ndimage::filters::{self, ExtendMode, LineElement};

/// `scipy.ndimage.correlate1d` with `origin=0`: correlate `input` with `weights` along
/// `axis`. `dtype` is the output type, an integer type, float32 or float64.
#[pyfunction]
#[pyo3(signature = (input, weights, axis, mode, cval, dtype))]
fn ndimage_correlate1d<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    weights: PyReadonlyArray1<'py, f64>,
    axis: usize,
    mode: &str,
    cval: f64,
    dtype: &Bound<'py, PyArrayDescr>,
) -> PyResult<Bound<'py, PyAny>> {
    let mode = ExtendMode::parse(mode)
        .ok_or_else(|| invalid(format!("boundary mode {mode:?} is not supported")))?;
    let weights = weights
        .as_slice()
        .map_err(|_| invalid("weights must be a contiguous float64 array"))?;
    if dtype.is_native_byteorder() == Some(false) {
        return Err(invalid(format!(
            "unsupported output dtype {}; use native byte order",
            dtype.str()?
        )));
    }
    let source = borrow(input)?;
    with_view!(source, view => correlate(py, view, weights, axis, mode, cval, dtype))
}

/// Correlate into a new array of the element type `dtype` names.
fn correlate<'py, T: LineElement>(
    py: Python<'py>,
    view: ArrayViewD<'_, T>,
    weights: &[f64],
    axis: usize,
    mode: ExtendMode,
    cval: f64,
    dtype: &Bound<'py, PyArrayDescr>,
) -> PyResult<Bound<'py, PyAny>> {
    macro_rules! run {
        ($output:ty) => {{
            let result = py
                .detach(|| filters::correlate1d::<T, $output>(view, weights, axis, mode, cval))
                .map_err(map_error)?;
            Ok(PyArray::from_owned_array(py, result).into_any())
        }};
    }
    match (dtype.kind(), dtype.itemsize()) {
        (b'u', 1) => run!(u8),
        (b'i', 1) => run!(i8),
        (b'u', 2) => run!(u16),
        (b'i', 2) => run!(i16),
        (b'u', 4) => run!(u32),
        (b'i', 4) => run!(i32),
        (b'u', 8) => run!(u64),
        (b'i', 8) => run!(i64),
        (b'f', 4) => run!(f32),
        (b'f', 8) => run!(f64),
        // SciPy stores a double into a bool array with a C cast that need not give 0 or 1.
        _ => Err(invalid(format!(
            "unsupported output dtype {}; use an integer type, float32 or float64",
            dtype.str()?
        ))),
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(ndimage_correlate1d, m)?)?;
    Ok(())
}
