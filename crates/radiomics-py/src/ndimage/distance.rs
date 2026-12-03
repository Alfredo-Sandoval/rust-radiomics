//! Python bindings for `radiomics::ndimage::distance`.
use crate::map_error;
use crate::ndimage::{borrow, with_view};
use numpy::{PyArray, PyArrayDyn};
use pyo3::prelude::*;
use radiomics::ndimage::distance;

/// Distances and feature indices, each present when requested.
type Transform<'py> = (
    Option<Bound<'py, PyArrayDyn<f64>>>,
    Option<Bound<'py, PyArrayDyn<i32>>>,
);

/// `scipy.ndimage.distance_transform_edt` of an input with at least one axis; `sampling`
/// holds one spacing per axis.
#[pyfunction]
#[pyo3(signature = (input, sampling, return_distances, return_indices))]
fn ndimage_distance_transform_edt<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    sampling: Option<Vec<f64>>,
    return_distances: bool,
    return_indices: bool,
) -> PyResult<Transform<'py>> {
    let source = borrow(input)?;
    let sampling = sampling.as_deref();
    let result = with_view!(source, view => py.detach(|| {
        distance::distance_transform_edt(view, sampling, return_distances, return_indices)
    }))
    .map_err(map_error)?;
    Ok((
        result
            .distances
            .map(|distances| PyArray::from_owned_array(py, distances)),
        result
            .indices
            .map(|indices| PyArray::from_owned_array(py, indices)),
    ))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(ndimage_distance_transform_edt, m)?)?;
    Ok(())
}
