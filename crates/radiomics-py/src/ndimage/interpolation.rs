//! Python bindings for `radiomics::ndimage::interpolation`.
use crate::ndimage::{borrow, readonly, with_view};
use crate::{invalid, map_error};
use numpy::{PyArray, PyArrayDescr, PyArrayDescrMethods, PyUntypedArray, PyUntypedArrayMethods};
use pyo3::prelude::*;
use radiomics::ndimage::interpolation::{self, ExtendMode};

/// Output element types `OutputElement` supports. Booleans are excluded: SciPy stores a
/// double into a bool array with a C cast whose result is not 0 or 1 in general.
#[derive(Clone, Copy)]
enum OutputType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F32,
    F64,
}

fn output_type(dtype: &Bound<'_, PyArrayDescr>) -> PyResult<OutputType> {
    let output = match (dtype.kind(), dtype.itemsize()) {
        (b'u', 1) => OutputType::U8,
        (b'i', 1) => OutputType::I8,
        (b'u', 2) => OutputType::U16,
        (b'i', 2) => OutputType::I16,
        (b'u', 4) => OutputType::U32,
        (b'i', 4) => OutputType::I32,
        (b'u', 8) => OutputType::U64,
        (b'i', 8) => OutputType::I64,
        (b'f', 4) => OutputType::F32,
        (b'f', 8) => OutputType::F64,
        _ => {
            return Err(invalid(format!(
                "unsupported output dtype {}; use an integer type, float32 or float64",
                dtype.str()?
            )));
        }
    };
    if dtype.is_native_byteorder() == Some(false) {
        return Err(invalid(format!(
            "unsupported output dtype {}; use native byte order",
            dtype.str()?
        )));
    }
    Ok(output)
}

/// Evaluate `$body` with `$element` naming the Rust type of `$output`.
macro_rules! with_output {
    ($output:expr, $element:ident => $body:expr) => {
        match $output {
            OutputType::U8 => {
                type $element = u8;
                $body
            }
            OutputType::I8 => {
                type $element = i8;
                $body
            }
            OutputType::U16 => {
                type $element = u16;
                $body
            }
            OutputType::I16 => {
                type $element = i16;
                $body
            }
            OutputType::U32 => {
                type $element = u32;
                $body
            }
            OutputType::I32 => {
                type $element = i32;
                $body
            }
            OutputType::U64 => {
                type $element = u64;
                $body
            }
            OutputType::I64 => {
                type $element = i64;
                $body
            }
            OutputType::F32 => {
                type $element = f32;
                $body
            }
            OutputType::F64 => {
                type $element = f64;
                $body
            }
        }
    };
}

fn extend_mode(mode: &str) -> PyResult<ExtendMode> {
    match mode {
        "constant" => Ok(ExtendMode::Constant),
        "nearest" => Ok(ExtendMode::Nearest),
        other => Err(invalid(format!(
            "mode must be 'constant' or 'nearest'; mode {other:?} is not supported"
        ))),
    }
}

fn spline_order(order: i64) -> PyResult<usize> {
    usize::try_from(order).map_err(|_| invalid(format!("order must be 0, 1 or 3, got {order}")))
}

fn float64_array<'py>(
    array: &Bound<'py, PyAny>,
    name: &str,
) -> PyResult<numpy::PyReadonlyArrayDyn<'py, f64>> {
    let array = array
        .cast::<PyUntypedArray>()
        .map_err(|_| invalid(format!("{name} must be a NumPy array")))?;
    readonly::<f64>(array)
}

/// `scipy.ndimage.map_coordinates` for spline orders 0, 1 and 3; `dtype` is the output type.
#[pyfunction]
#[pyo3(signature = (input, coordinates, dtype, order, mode, cval, prefilter))]
#[allow(clippy::too_many_arguments)]
fn ndimage_map_coordinates<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    coordinates: &Bound<'py, PyAny>,
    dtype: &Bound<'py, PyArrayDescr>,
    order: i64,
    mode: &str,
    cval: f64,
    prefilter: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let order = spline_order(order)?;
    let mode = extend_mode(mode)?;
    let output = output_type(dtype)?;
    let source = borrow(input)?;
    let coordinates = float64_array(coordinates, "coordinates")?;
    let coordinates = coordinates.as_array();
    with_view!(source, view => with_output!(output, Element => {
        let result = py
            .detach(|| {
                interpolation::map_coordinates_with_prefilter::<_, Element>(view, coordinates, order, mode, cval, prefilter)
            })
            .map_err(map_error)?;
        Ok(PyArray::from_owned_array(py, result).into_any())
    }))
}

/// `scipy.ndimage.affine_transform` for spline orders 0, 1 and 3; `offset` holds one value per
/// input axis and `dtype` is the output type.
#[pyfunction]
#[pyo3(signature = (input, matrix, offset, output_shape, dtype, order, mode, cval, prefilter))]
#[allow(clippy::too_many_arguments)]
fn ndimage_affine_transform<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    matrix: &Bound<'py, PyAny>,
    offset: &Bound<'py, PyAny>,
    output_shape: Vec<i64>,
    dtype: &Bound<'py, PyArrayDescr>,
    order: i64,
    mode: &str,
    cval: f64,
    prefilter: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let order = spline_order(order)?;
    let mode = extend_mode(mode)?;
    let output = output_type(dtype)?;
    let output_shape = output_shape
        .iter()
        .map(|&len| usize::try_from(len))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid("output_shape must not be negative"))?;
    let source = borrow(input)?;
    let matrix = float64_array(matrix, "matrix")?;
    let matrix = matrix.as_array();
    let offset = float64_array(offset, "offset")?;
    if offset.ndim() != 1 {
        return Err(invalid("offset must be a scalar or a sequence"));
    }
    let offset = offset.as_slice()?;
    with_view!(source, view => with_output!(output, Element => {
        let result = py
            .detach(|| {
                interpolation::affine_transform_with_prefilter::<_, Element>(
                    view,
                    matrix,
                    offset,
                    &output_shape,
                    order,
                    mode,
                    cval,
                    prefilter,
                )
            })
            .map_err(map_error)?;
        Ok(PyArray::from_owned_array(py, result).into_any())
    }))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(ndimage_map_coordinates, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_affine_transform, m)?)?;
    Ok(())
}
