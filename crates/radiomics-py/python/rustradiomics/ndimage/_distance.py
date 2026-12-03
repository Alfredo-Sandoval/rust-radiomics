"""``distance_transform_edt`` with the semantics of ``scipy.ndimage`` 1.18.

Distances and feature indices match SciPy bit for bit, including SciPy's choice among
equidistant zero elements. ``sampling`` must be finite.
"""

from collections.abc import Sequence
from typing import Literal, overload

import numpy as np
from numpy.typing import ArrayLike, NDArray

from rustradiomics import _native
from rustradiomics.errors import InvalidInputError

type _Distances = NDArray[np.float64]
type _Indices = NDArray[np.int32]


def _sampling(sampling: float | Sequence[float] | None, ndim: int) -> list[float] | None:
    if sampling is None:
        return None
    values = np.asarray(sampling, dtype=np.float64)
    if values.ndim == 0:
        return [float(values)] * ndim
    if values.ndim != 1:
        raise InvalidInputError("sampling must be a number or a sequence of numbers")
    return [float(value) for value in values]


def _distances_from(features: _Indices, sampling: list[float] | None) -> _Distances:
    # The NumPy expression of SciPy's `distance_transform_edt`.
    offsets = (features - np.indices(features.shape[1:], dtype=features.dtype)).astype(np.float64)
    if sampling is not None:
        for axis, spacing in enumerate(sampling):
            offsets[axis, ...] *= spacing
    np.multiply(offsets, offsets, offsets)
    return np.sqrt(np.add.reduce(offsets, axis=0))


@overload
def distance_transform_edt(
    input: ArrayLike,
    sampling: float | Sequence[float] | None = None,
    return_distances: Literal[True] = True,
    return_indices: Literal[False] = False,
    distances: None = None,
    indices: None = None,
) -> _Distances: ...
@overload
def distance_transform_edt(
    input: ArrayLike,
    sampling: float | Sequence[float] | None = None,
    return_distances: Literal[True] = True,
    *,
    return_indices: Literal[True],
    distances: None = None,
    indices: None = None,
) -> tuple[_Distances, _Indices]: ...
@overload
def distance_transform_edt(
    input: ArrayLike,
    sampling: float | Sequence[float] | None = None,
    return_distances: bool = True,
    return_indices: bool = False,
    distances: _Distances | None = None,
    indices: _Indices | None = None,
) -> _Distances | _Indices | tuple[_Distances, _Indices] | None: ...
def distance_transform_edt(
    input: ArrayLike,
    sampling: float | Sequence[float] | None = None,
    return_distances: bool = True,
    return_indices: bool = False,
    distances: _Distances | None = None,
    indices: _Indices | None = None,
) -> _Distances | _Indices | tuple[_Distances, _Indices] | None:
    """Euclidean distance from every nonzero element of ``input`` to the nearest zero
    element, like ``scipy.ndimage.distance_transform_edt``.

    ``sampling`` is the spacing along each axis, one number for all axes or one per axis.
    With ``return_indices``, the feature transform gives the index of that nearest zero
    element along each axis, with shape ``(input.ndim, *input.shape)``. Results go into
    ``distances`` (float64) and ``indices`` (int32) when given, as in SciPy, and are
    returned otherwise.
    """
    errors: list[str] = []
    if not return_distances and not return_indices:
        errors.append("at least one of return_distances/return_indices must be True")
    if distances is not None and not return_distances:
        errors.append("return_distances must be True if distances is supplied")
    if indices is not None and not return_indices:
        errors.append("return_indices must be True if indices is supplied")
    if errors:
        raise InvalidInputError(", ".join(errors))
    image = np.atleast_1d(np.asarray(input))
    spacing = _sampling(sampling, image.ndim)
    if distances is not None and (distances.shape != image.shape or distances.dtype != np.float64):
        raise InvalidInputError("distances must be a float64 array shaped like the input")
    if indices is not None and (
        indices.shape != (image.ndim, *image.shape) or indices.dtype != np.int32
    ):
        raise InvalidInputError(
            "indices must be an int32 array of shape (input.ndim, *input.shape)"
        )
    dt, ft = _native.ndimage_distance_transform_edt(
        image, spacing, return_distances, return_indices
    )
    if indices is not None and ft is not None:
        if ft.size and ft.flat[0] < 0:
            # Without zero elements SciPy writes only the first plane of `indices` and
            # measures distances to whatever the other planes held.
            indices[0] = -1
            if return_distances:
                dt = _distances_from(indices, spacing)
        else:
            indices[...] = ft
    if distances is not None and dt is not None:
        distances[...] = dt
    if return_distances and distances is None:
        assert dt is not None
        if return_indices and indices is None:
            assert ft is not None
            return dt, ft
        return dt
    if return_indices and indices is None:
        assert ft is not None
        return ft
    return None
