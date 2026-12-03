"""``gaussian_filter1d`` with the semantics of ``scipy.ndimage`` 1.18.

``order`` must be 0; every boundary mode is supported. Results match SciPy bit for bit:
the weights come from the NumPy expression SciPy evaluates, and the native correlation
follows the boundary extension and accumulation order of SciPy's C code. ``output`` may
be a dtype (an integer type, float32 or float64) or an array to write into.
"""

import numbers
from typing import TypeIs

import numpy as np
from numpy.typing import ArrayLike, DTypeLike, NDArray

from rustradiomics import _native
from rustradiomics._types import HostArray
from rustradiomics.errors import InvalidInputError


def _gaussian_kernel1d(sigma: float, radius: int) -> NDArray[np.float64]:
    # SciPy's `_gaussian_kernel1d` at order 0. NumPy's `exp` and pairwise `sum` round
    # differently from scalar code, so the weights must come from this expression, with
    # `sigma` of the caller's type.
    sigma2 = sigma * sigma
    x = np.arange(-radius, radius + 1)
    phi_x = np.exp(-0.5 / sigma2 * x**2)
    return phi_x / phi_x.sum()


def _is_array(output: HostArray | DTypeLike | None) -> TypeIs[HostArray]:
    return isinstance(output, np.ndarray)


def gaussian_filter1d(
    input: ArrayLike,
    sigma: float,
    axis: int = -1,
    order: int = 0,
    output: HostArray | DTypeLike | None = None,
    mode: str = "reflect",
    cval: float = 0.0,
    truncate: float = 4.0,
    *,
    radius: int | None = None,
) -> HostArray:
    """Smooth ``input`` along ``axis`` with a Gaussian of standard deviation ``sigma``, like
    ``scipy.ndimage.gaussian_filter1d``.

    The kernel has radius ``radius``, or ``int(truncate * sigma + 0.5)`` samples when
    ``radius`` is None, and samples past the ends of each line follow ``mode``.
    """
    if order != 0:
        raise InvalidInputError("only order=0 is supported")
    image = np.asarray(input)
    lw: object = int(truncate * float(sigma) + 0.5) if radius is None else radius
    if not isinstance(lw, numbers.Integral) or int(lw) < 0:
        raise InvalidInputError("Radius must be a nonnegative integer.")
    # Reversed because SciPy correlates rather than convolves.
    weights = np.ascontiguousarray(_gaussian_kernel1d(sigma, int(lw))[::-1])
    if not -image.ndim <= axis < image.ndim:
        raise InvalidInputError(f"axis {axis} is out of bounds for array of dimension {image.ndim}")
    if _is_array(output):
        if output.shape != image.shape:
            raise InvalidInputError("output shape not correct")
        same = output.ctypes.data == image.ctypes.data and output.strides == image.strides
        if not same and np.may_share_memory(output, image):
            raise InvalidInputError("output must not overlap input unless it is input itself")
        dtype = output.dtype
    else:
        dtype = np.dtype(image.dtype.name if output is None else output)
    result = _native.ndimage_correlate1d(
        image, weights, axis % image.ndim, mode, float(cval), dtype
    )
    if _is_array(output):
        output[...] = result
        return output
    return result
