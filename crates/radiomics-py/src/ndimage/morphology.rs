//! Python bindings for `radiomics::ndimage::morphology`.
use crate::map_error;
use crate::ndimage::{Borrowed, borrow, with_view};
use numpy::PyArray;
use pyo3::prelude::*;
use radiomics::ndarray::{ArrayD, ArrayViewD};
use radiomics::ndimage::morphology;

/// A boolean NumPy view of the 0 and 1 bytes of `bytes`.
fn boolean<'py>(py: Python<'py>, bytes: ArrayD<u8>) -> PyResult<Bound<'py, PyAny>> {
    PyArray::from_owned_array(py, bytes).call_method1("view", (numpy::dtype::<bool>(py),))
}

/// Run `f` with the mask as zero and nonzero bytes, borrowing a boolean or `uint8` mask.
fn with_mask<R>(
    mask: Option<&Bound<'_, PyAny>>,
    f: impl FnOnce(Option<&ArrayViewD<'_, u8>>) -> R,
) -> PyResult<R> {
    let Some(mask) = mask else {
        return Ok(f(None));
    };
    match borrow(mask)? {
        Borrowed::Bool(a) | Borrowed::U8(a) => Ok(f(Some(&a.as_array()))),
        other => {
            let owned = with_view!(&other, v => morphology::nonzero(&v));
            Ok(f(Some(&owned.view())))
        }
    }
}

macro_rules! iterated {
    ($name:ident, $core:ident, $doc:literal) => {
        #[doc = $doc]
        #[pyfunction]
        fn $name<'py>(
            py: Python<'py>,
            input: &Bound<'py, PyAny>,
            connectivity: usize,
            iterations: i64,
            mask: Option<&Bound<'py, PyAny>>,
            border_value: bool,
        ) -> PyResult<Bound<'py, PyAny>> {
            let borrowed = borrow(input)?;
            let out = with_mask(mask, |mask| {
                with_view!(&borrowed, v => py.detach(|| {
                    morphology::$core(&v, connectivity, iterations, mask, border_value)
                }))
            })?
            .map_err(map_error)?;
            boolean(py, out)
        }
    };
}

iterated!(
    ndimage_binary_erosion,
    binary_erosion,
    "Binary erosion of the nonzero voxels."
);
iterated!(
    ndimage_binary_dilation,
    binary_dilation,
    "Binary dilation of the nonzero voxels."
);
iterated!(
    ndimage_binary_opening,
    binary_opening,
    "Erosion followed by dilation."
);

/// Dilation of the nonzero voxels repeated until it stops changing.
#[pyfunction]
fn ndimage_binary_propagation<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    connectivity: usize,
    mask: Option<&Bound<'py, PyAny>>,
    border_value: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let borrowed = borrow(input)?;
    let out = with_mask(mask, |mask| {
        with_view!(&borrowed, v => py.detach(|| {
            morphology::binary_propagation(&v, connectivity, mask, border_value)
        }))
    })?
    .map_err(map_error)?;
    boolean(py, out)
}

/// Fill the background not reachable from the array border.
#[pyfunction]
fn ndimage_binary_fill_holes<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    connectivity: usize,
) -> PyResult<Bound<'py, PyAny>> {
    let borrowed = borrow(input)?;
    let out =
        with_view!(&borrowed, v => py.detach(|| morphology::binary_fill_holes(&v, connectivity)))
            .map_err(map_error)?;
    boolean(py, out)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(ndimage_binary_erosion, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_binary_dilation, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_binary_opening, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_binary_propagation, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_binary_fill_holes, m)?)?;
    Ok(())
}
