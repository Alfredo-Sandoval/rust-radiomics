"""Binary morphology with the semantics of ``scipy.ndimage`` 1.18 for face, edge and corner
connectivity structures, origin 0 and a freshly allocated boolean output."""

from __future__ import annotations

import operator

import numpy as np
from numpy.typing import ArrayLike, NDArray

from rustradiomics import _native
from rustradiomics._types import HostArray
from rustradiomics.errors import InvalidInputError

_NO_OUTPUT = "output must be None; the result is returned as a new array"


def generate_binary_structure(rank: int, connectivity: int) -> NDArray[np.bool_]:
    """Return the ``3**rank`` structuring element joining voxels within ``connectivity`` steps.

    Connectivity 1 joins voxels sharing a face and ``rank`` joins voxels sharing a corner.
    """
    if connectivity < 1:
        connectivity = 1
    if rank < 1:
        return np.array(True, dtype=bool)
    reach = np.add.reduce(np.fabs(np.indices([3] * rank) - 1), 0)
    return reach <= connectivity


def structure_connectivity(structure: ArrayLike | None, ndim: int) -> int:
    """Return the connectivity ``c`` of a structure equal to ``generate_binary_structure(ndim, c)``.

    ``None`` is the default structure of connectivity 1. Any other structure is rejected.
    """
    if structure is None:
        return 1
    array = np.asarray(structure, dtype=bool)
    for connectivity in range(1, ndim + 1):
        expected = generate_binary_structure(ndim, connectivity)
        if array.shape == expected.shape and np.array_equal(array, expected):
            return connectivity
    raise InvalidInputError(
        f"structure must be generate_binary_structure({ndim}, c) for some c in 1..{ndim}"
    )


def as_input(input: ArrayLike) -> HostArray:
    """Return ``input`` as an array of at least one dimension."""
    array = np.asarray(input)
    if array.ndim < 1:
        raise InvalidInputError("input must have at least one dimension")
    return array


def _check_origin(origin: int | ArrayLike) -> None:
    if np.any(np.asarray(origin) != 0):
        raise InvalidInputError("origin must be 0")


def _check_border(border_value: int | bool) -> bool:
    if border_value not in (0, 1):
        raise InvalidInputError("border_value must be 0 or 1")
    return bool(border_value)


def _check_mask(mask: ArrayLike | None, shape: tuple[int, ...]) -> HostArray | None:
    if mask is None:
        return None
    array = np.asarray(mask)
    if array.shape != shape:
        raise InvalidInputError("mask and input must have equal shapes")
    return array


def _later_mask(mask: HostArray | None, iterations: int, brute_force: bool) -> HostArray | None:
    """The mask SciPy applies after the first pass, when it differs from ``mask``.

    Without ``brute_force``, SciPy casts the mask to int8 for every pass after the first,
    so values such as 0.5, NaN or 256 stop counting as inside. bool, int8 and uint8 masks
    survive the cast unchanged.
    """
    if mask is None or iterations == 1 or brute_force or mask.dtype.itemsize == 1:
        return None
    later = mask.astype(np.int8)
    return None if np.array_equal(later != 0, mask != 0) else later


def _check_iterations(iterations: int) -> int:
    try:
        return operator.index(iterations)
    except TypeError:
        raise InvalidInputError("iterations must be an integer") from None


def binary_erosion(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    iterations: int = 1,
    mask: ArrayLike | None = None,
    output: None = None,
    border_value: int = 0,
    origin: int | ArrayLike = 0,
    brute_force: bool = False,
) -> NDArray[np.bool_]:
    """Erode the nonzero voxels of ``input`` like ``scipy.ndimage.binary_erosion``.

    ``structure`` is ``None`` or a face, edge or corner connectivity structure, ``output`` is
    ``None`` and ``origin`` is 0. ``iterations < 1`` repeats until the result stops changing.
    As in SciPy, passes after the first test ``mask.astype(np.int8)`` unless ``brute_force``.
    """
    if output is not None:
        raise InvalidInputError(_NO_OUTPUT)
    _check_origin(origin)
    array = as_input(input)
    connectivity = structure_connectivity(structure, array.ndim)
    count = _check_iterations(iterations)
    checked = _check_mask(mask, array.shape)
    border = _check_border(border_value)
    later = _later_mask(checked, count, brute_force)
    if later is None:
        return _native.ndimage_binary_erosion(array, connectivity, count, checked, border)
    first = _native.ndimage_binary_erosion(array, connectivity, 1, checked, border)
    rest = count - 1 if count > 1 else count
    return _native.ndimage_binary_erosion(first, connectivity, rest, later, border)


def binary_dilation(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    iterations: int = 1,
    mask: ArrayLike | None = None,
    output: None = None,
    border_value: int = 0,
    origin: int | ArrayLike = 0,
    brute_force: bool = False,
) -> NDArray[np.bool_]:
    """Dilate the nonzero voxels of ``input`` like ``scipy.ndimage.binary_dilation``.

    The supported arguments are those of `binary_erosion`.
    """
    if output is not None:
        raise InvalidInputError(_NO_OUTPUT)
    _check_origin(origin)
    array = as_input(input)
    connectivity = structure_connectivity(structure, array.ndim)
    count = _check_iterations(iterations)
    checked = _check_mask(mask, array.shape)
    border = _check_border(border_value)
    later = _later_mask(checked, count, brute_force)
    if later is None:
        return _native.ndimage_binary_dilation(array, connectivity, count, checked, border)
    first = _native.ndimage_binary_dilation(array, connectivity, 1, checked, border)
    rest = count - 1 if count > 1 else count
    return _native.ndimage_binary_dilation(first, connectivity, rest, later, border)


def binary_opening(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    iterations: int = 1,
    output: None = None,
    origin: int | ArrayLike = 0,
    mask: ArrayLike | None = None,
    border_value: int = 0,
    brute_force: bool = False,
) -> NDArray[np.bool_]:
    """Open ``input`` like ``scipy.ndimage.binary_opening``: erosion, then dilation.

    The supported arguments are those of `binary_erosion`.
    """
    if output is not None:
        raise InvalidInputError(_NO_OUTPUT)
    _check_origin(origin)
    array = as_input(input)
    connectivity = structure_connectivity(structure, array.ndim)
    count = _check_iterations(iterations)
    checked = _check_mask(mask, array.shape)
    border = _check_border(border_value)
    if _later_mask(checked, count, brute_force) is None:
        return _native.ndimage_binary_opening(array, connectivity, count, checked, border)
    eroded = binary_erosion(array, structure, count, checked, None, border_value, 0, brute_force)
    return binary_dilation(eroded, structure, count, checked, None, border_value, 0, brute_force)


def binary_propagation(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    mask: ArrayLike | None = None,
    output: None = None,
    border_value: int = 0,
    origin: int | ArrayLike = 0,
) -> NDArray[np.bool_]:
    """Grow the nonzero voxels of ``input`` through ``mask`` like
    ``scipy.ndimage.binary_propagation``.

    The supported arguments are those of `binary_erosion`.
    """
    if output is not None:
        raise InvalidInputError(_NO_OUTPUT)
    _check_origin(origin)
    array = as_input(input)
    connectivity = structure_connectivity(structure, array.ndim)
    checked = _check_mask(mask, array.shape)
    border = _check_border(border_value)
    later = _later_mask(checked, -1, False)
    if later is None:
        return _native.ndimage_binary_propagation(array, connectivity, checked, border)
    first = _native.ndimage_binary_dilation(array, connectivity, 1, checked, border)
    return _native.ndimage_binary_propagation(first, connectivity, later, border)


def binary_fill_holes(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    output: None = None,
    origin: int | ArrayLike = 0,
) -> NDArray[np.bool_]:
    """Fill the holes of ``input`` like ``scipy.ndimage.binary_fill_holes``.

    A hole is background that no path through background steps of ``structure`` joins to the
    array border. The supported arguments are those of `binary_erosion`.
    """
    if output is not None:
        raise InvalidInputError(_NO_OUTPUT)
    _check_origin(origin)
    array = as_input(input)
    return _native.ndimage_binary_fill_holes(array, structure_connectivity(structure, array.ndim))
