//! Python bindings for `radiomics::ndimage::measurements`.
use crate::ndimage::{Borrowed, borrow, with_view};
use crate::{invalid, map_error};
use numpy::{PyArray, PyArrayDyn, PyArrayMethods, PyUntypedArray};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyNone, PyTuple};
use radiomics::ndimage::measurements;

/// Label the connected components of the nonzero voxels. Returns the `int32` labels and
/// their count.
#[pyfunction]
fn ndimage_label<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    connectivity: usize,
) -> PyResult<(Bound<'py, PyArrayDyn<i32>>, usize)> {
    let borrowed = borrow(input)?;
    let (labels, count) =
        with_view!(&borrowed, v => py.detach(|| measurements::label(&v, connectivity)))
            .map_err(map_error)?;
    Ok((PyArray::from_owned_array(py, labels), count))
}

/// Borrow an integer or boolean array with its own strides, so a cropped view is read in
/// place. Arrays that are not native-endian and aligned go through [`borrow`].
fn borrow_strided<'py>(array: &Bound<'py, PyAny>) -> PyResult<Borrowed<'py>> {
    let strided = array.cast::<PyUntypedArray>().ok().filter(|a| {
        a.getattr("flags")
            .and_then(|f| f.getattr("aligned"))
            .and_then(|f| f.extract::<bool>())
            .unwrap_or(false)
    });
    if let Some(a) = strided {
        macro_rules! direct {
            ($($variant:ident: $type:ty),*) => {$(
                if let Ok(typed) = a.cast::<PyArrayDyn<$type>>() {
                    return Ok(Borrowed::$variant(typed.try_readonly()?));
                }
            )*};
        }
        direct!(U8: u8, I8: i8, U16: u16, I16: i16, U32: u32, I32: i32, U64: u64, I64: i64);
    }
    borrow(array)
}

/// The box of each label `1..=max_label` as a tuple of slices, `None` for an absent label.
/// A `max_label` below 1 searches up to the largest value of the array.
#[pyfunction]
fn ndimage_find_objects<'py>(
    py: Python<'py>,
    input: &Bound<'py, PyAny>,
    max_label: i64,
) -> PyResult<Bound<'py, PyList>> {
    let borrowed = borrow_strided(input)?;
    macro_rules! objects {
        ($($variant:ident),*) => {
            match &borrowed {
                $(Borrowed::$variant(a) => {
                    let v = a.as_array();
                    let max = if max_label < 1 {
                        usize::try_from(measurements::max_label(&v).map_err(map_error)?.max(0))
                            .map_err(|_| invalid("largest label is too large"))?
                    } else {
                        max_label as usize
                    };
                    py.detach(|| measurements::find_objects(&v, max))
                })*
                Borrowed::F32(_) | Borrowed::F64(_) => {
                    return Err(invalid("input must contain integer labels"));
                }
            }
        };
    }
    let found = objects!(Bool, U8, I8, U16, I16, U32, I32, U64, I64).map_err(map_error)?;
    let slice = py.import("builtins")?.getattr("slice")?;
    let list = PyList::empty(py);
    for entry in found {
        match entry {
            None => list.append(PyNone::get(py))?,
            Some(ranges) => {
                let slices = ranges
                    .into_iter()
                    .map(|r| slice.call1((r.start, r.end)))
                    .collect::<PyResult<Vec<_>>>()?;
                list.append(PyTuple::new(py, slices)?)?;
            }
        }
    }
    Ok(list)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(ndimage_label, m)?)?;
    m.add_function(wrap_pyfunction!(ndimage_find_objects, m)?)?;
    Ok(())
}
