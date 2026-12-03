"""Connected-component labeling and object extents with the semantics of ``scipy.ndimage`` 1.18."""

from __future__ import annotations

import numpy as np
from numpy.typing import ArrayLike, NDArray

from rustradiomics import _native
from rustradiomics.errors import InvalidInputError
from rustradiomics.ndimage._morphology import as_input, structure_connectivity


def label(
    input: ArrayLike,
    structure: ArrayLike | None = None,
    output: type[np.int32] | np.dtype[np.int32] | None = None,
) -> tuple[NDArray[np.int32], int]:
    """Label the connected components of the nonzero voxels like ``scipy.ndimage.label``.

    ``structure`` is ``None`` or a face, edge or corner connectivity structure. ``output`` is
    ``None`` or the ``int32`` dtype. Components are numbered in the C order of their first
    voxel. Returns the labels and the number of components.
    """
    if output is not None and np.dtype(output) != np.int32:
        raise InvalidInputError("output must be None or the int32 dtype")
    array = as_input(input)
    return _native.ndimage_label(array, structure_connectivity(structure, array.ndim))


def find_objects(input: ArrayLike, max_label: int = 0) -> list[tuple[slice, ...] | None]:
    """Return the boxes of the labels ``1..max_label`` like ``scipy.ndimage.find_objects``.

    ``input`` holds integer labels. A label that is absent gives ``None``. ``max_label < 1``
    searches up to the largest label,
    which a boolean ``input`` does not support.
    """
    array = as_input(input)
    if array.dtype.kind not in "biu":
        raise InvalidInputError("input must contain integer labels")
    if array.dtype.kind == "b" and max_label < 1:
        raise InvalidInputError("a boolean input needs max_label >= 1")
    return _native.ndimage_find_objects(array, int(max_label))
