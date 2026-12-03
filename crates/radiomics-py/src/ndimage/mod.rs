//! Python bindings for `radiomics::ndimage`. Inputs are borrowed from NumPy without a copy
//! and read while the GIL is released; results are new NumPy arrays.
use crate::invalid;
use numpy::{
    Element, PyArrayDescrMethods, PyArrayDyn, PyArrayMethods, PyReadonlyArrayDyn, PyUntypedArray,
    PyUntypedArrayMethods,
};
use pyo3::prelude::*;
use pyo3::types::PyDict;

mod distance;
mod filters;
mod interpolation;
mod measurements;
mod morphology;

/// A NumPy array borrowed read-only, by element type. Boolean arrays are read as bytes,
/// because NumPy booleans may hold any nonzero byte; nonzero means true.
pub(crate) enum Borrowed<'py> {
    Bool(PyReadonlyArrayDyn<'py, u8>),
    U8(PyReadonlyArrayDyn<'py, u8>),
    I8(PyReadonlyArrayDyn<'py, i8>),
    U16(PyReadonlyArrayDyn<'py, u16>),
    I16(PyReadonlyArrayDyn<'py, i16>),
    U32(PyReadonlyArrayDyn<'py, u32>),
    I32(PyReadonlyArrayDyn<'py, i32>),
    U64(PyReadonlyArrayDyn<'py, u64>),
    I64(PyReadonlyArrayDyn<'py, i64>),
    F32(PyReadonlyArrayDyn<'py, f32>),
    F64(PyReadonlyArrayDyn<'py, f64>),
}

/// Borrow `array` as a C-contiguous, aligned, native-endian array of `T`. NumPy returns
/// the array itself when it already meets these requirements, and a converted copy only
/// when it does not.
pub(crate) fn readonly<'py, T: Element>(
    array: &Bound<'py, PyUntypedArray>,
) -> PyResult<PyReadonlyArrayDyn<'py, T>> {
    let py = array.py();
    let kwargs = PyDict::new(py);
    kwargs.set_item("dtype", numpy::dtype::<T>(py))?;
    kwargs.set_item("requirements", ["C", "A", "E"])?;
    let required = py
        .import("numpy")?
        .call_method("require", (array,), Some(&kwargs))?
        .cast_into::<PyArrayDyn<T>>()?;
    Ok(required.try_readonly()?)
}

/// Borrow a real numeric or boolean array without converting its element type.
pub(crate) fn borrow<'py>(array: &Bound<'py, PyAny>) -> PyResult<Borrowed<'py>> {
    let array = array
        .cast::<PyUntypedArray>()
        .map_err(|_| invalid("input must be a NumPy array"))?;
    let dtype = array.dtype();
    Ok(match (dtype.kind(), dtype.itemsize()) {
        (b'b', 1) => {
            let bytes = readonly::<bool>(array)?
                .as_untyped()
                .call_method1("view", (numpy::dtype::<u8>(array.py()),))?
                .cast_into::<PyArrayDyn<u8>>()?;
            Borrowed::Bool(bytes.try_readonly()?)
        }
        (b'u', 1) => Borrowed::U8(readonly(array)?),
        (b'i', 1) => Borrowed::I8(readonly(array)?),
        (b'u', 2) => Borrowed::U16(readonly(array)?),
        (b'i', 2) => Borrowed::I16(readonly(array)?),
        (b'u', 4) => Borrowed::U32(readonly(array)?),
        (b'i', 4) => Borrowed::I32(readonly(array)?),
        (b'u', 8) => Borrowed::U64(readonly(array)?),
        (b'i', 8) => Borrowed::I64(readonly(array)?),
        (b'f', 4) => Borrowed::F32(readonly(array)?),
        (b'f', 8) => Borrowed::F64(readonly(array)?),
        _ => {
            return Err(invalid(format!(
                "unsupported input dtype {}; use bool, an integer type, float32 or float64",
                dtype.str()?
            )));
        }
    })
}

/// Evaluate `$body` with `$view` bound to the `ArrayViewD` of whichever element type
/// `$borrowed` holds. A boolean array arrives as its `u8` bytes.
macro_rules! with_view {
    ($borrowed:expr, $view:ident => $body:expr) => {
        match $borrowed {
            $crate::ndimage::Borrowed::Bool(a) | $crate::ndimage::Borrowed::U8(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::I8(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::U16(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::I16(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::U32(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::I32(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::U64(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::I64(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::F32(a) => {
                let $view = a.as_array();
                $body
            }
            $crate::ndimage::Borrowed::F64(a) => {
                let $view = a.as_array();
                $body
            }
        }
    };
}
pub(crate) use with_view;

/// Add every `ndimage_*` function to the native module.
pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    crate::ndimage::distance::register(m)?;
    crate::ndimage::filters::register(m)?;
    crate::ndimage::interpolation::register(m)?;
    crate::ndimage::measurements::register(m)?;
    crate::ndimage::morphology::register(m)?;
    Ok(())
}
