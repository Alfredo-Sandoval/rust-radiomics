"""Image operations with the semantics of ``scipy.ndimage`` 1.18, run natively.

Each function matches the SciPy function of the same name for the arguments it accepts
and raises ``InvalidInputError`` for arguments it does not support.
"""

from rustradiomics.ndimage._distance import distance_transform_edt
from rustradiomics.ndimage._filters import gaussian_filter1d
from rustradiomics.ndimage._interpolation import affine_transform, map_coordinates
from rustradiomics.ndimage._measurements import find_objects, label
from rustradiomics.ndimage._morphology import (
    binary_dilation,
    binary_erosion,
    binary_fill_holes,
    binary_opening,
    binary_propagation,
    generate_binary_structure,
)

__all__ = [
    "affine_transform",
    "binary_dilation",
    "binary_erosion",
    "binary_fill_holes",
    "binary_opening",
    "binary_propagation",
    "distance_transform_edt",
    "find_objects",
    "gaussian_filter1d",
    "generate_binary_structure",
    "label",
    "map_coordinates",
]
