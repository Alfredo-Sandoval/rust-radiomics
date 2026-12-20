"""``map_coordinates`` and ``affine_transform`` with the semantics of ``scipy.ndimage`` 1.18.

Both support spline orders 0, 1 and 3 and the ``'constant'`` and ``'nearest'`` modes, and
use cubic interpolation by default. Orders 0 and 1 ignore ``prefilter``.
``output`` is ``None`` (the input dtype) or an integer, float32 or float64 dtype; output
arrays are not supported.
"""

from collections.abc import Sequence

import numpy as np
from numpy.typing import ArrayLike, DTypeLike, NDArray

from rustradiomics import _native
from rustradiomics._types import HostArray
from rustradiomics.errors import InvalidInputError


def _output_dtype(output: DTypeLike | None, image: HostArray) -> np.dtype[np.generic]:
    if output is None:
        return np.dtype(image.dtype.name)
    if isinstance(output, np.ndarray):
        # SciPy would write into this array; refuse rather than return a new one.
        raise InvalidInputError("output arrays are not supported; pass a dtype")
    return np.dtype(output)


def _real(values: ArrayLike, name: str) -> NDArray[np.float64]:
    array = np.asarray(values)
    if np.iscomplexobj(array):
        raise InvalidInputError(f"complex {name} are not supported")
    return np.asarray(array, dtype=np.float64)


def map_coordinates(
    input: ArrayLike,
    coordinates: ArrayLike,
    output: DTypeLike | None = None,
    order: int = 3,
    mode: str = "constant",
    cval: float = 0.0,
    prefilter: bool = True,
) -> HostArray:
    """Sample ``input`` at ``coordinates``, of shape ``(input.ndim, ...)``, by spline
    interpolation. Pass ``order=0`` for nearest neighbor or ``order=1`` for linear.
    The default is cubic (order 3). Pass ``prefilter=False`` for spline coefficients.
    """
    image = np.asarray(input)
    return _native.ndimage_map_coordinates(
        image,
        _real(coordinates, "coordinates"),
        _output_dtype(output, image),
        order,
        mode,
        cval,
        prefilter,
    )


def affine_transform(
    input: ArrayLike,
    matrix: ArrayLike,
    offset: ArrayLike = 0.0,
    output_shape: Sequence[int] | None = None,
    output: DTypeLike | None = None,
    order: int = 3,
    mode: str = "constant",
    cval: float = 0.0,
    prefilter: bool = True,
) -> HostArray:
    """Resample ``input`` at ``matrix @ o + offset`` for each output index ``o``, by spline
    interpolation. Pass ``order=0`` for nearest neighbor or ``order=1`` for linear.
    The default is cubic (order 3). Pass ``prefilter=False`` for spline coefficients.

    ``matrix`` may be ``(ndim, ndim)``, a diagonal ``(ndim,)``, or homogeneous
    ``(ndim + 1, ndim + 1)`` or ``(ndim, ndim + 1)``. ``output_shape`` defaults to the
    input shape.
    """
    image = np.asarray(input)
    offsets = _real(offset, "offsets")
    if offsets.ndim == 0:
        offsets = np.full(image.ndim, offsets)
    return _native.ndimage_affine_transform(
        image,
        _real(matrix, "matrices"),
        offsets,
        image.shape if output_shape is None else tuple(output_shape),
        _output_dtype(output, image),
        order,
        mode,
        cval,
        prefilter,
    )
