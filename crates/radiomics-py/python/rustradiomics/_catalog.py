"""Read-only feature definitions from the native catalog."""

from dataclasses import dataclass
from functools import cache
from typing import Literal

from rustradiomics import _native
from rustradiomics.config.settings import list_features
from rustradiomics.errors import InvalidInputError


@dataclass(frozen=True)
class FeatureSpec:
    """A selectable feature. Missing IBSI fields are None for extensions."""

    family: str
    name: str
    default: bool
    ibsi_id: str | None
    ibsi_title: str | None
    units: str | None

    @property
    def key(self) -> str:
        """Name accepted by Settings.features, without an image prefix."""
        return f"{self.family}_{self.name}"

    @property
    def description(self) -> str:
        """A short description, including for features without an IBSI title."""
        if self.key in _DESCRIPTIONS:
            return _DESCRIPTIONS[self.key]
        if self.family == "momentinvariant":
            measure = _MOMENTS[self.name[-2:]]
            density = "intensity" if self.name.startswith("Intensity") else "shape"
            return f"{measure} for the normalized {density} distribution."
        if self.ibsi_title is None:
            return self.name
        title = self.ibsi_title.replace(r"\ :sup:`th`", "th")
        if self.family == "ivh" and self.name.endswith(("10", "90")):
            return f"{title} {self.name[-2:]}%."
        if self.family in _MATRICES:
            return f"{title} from the {_MATRICES[self.family]}."
        return f"{title}."


_MATRICES = {
    "glcm": "gray-level co-occurrence matrix",
    "glrlm": "gray-level run-length matrix",
    "glszm": "gray-level size zone matrix",
    "gldzm": "gray-level distance zone matrix",
    "gldm": "gray-level dependence matrix",
    "ngtdm": "neighborhood gray-tone difference matrix",
}
_MOMENTS = {
    "I1": "Trace of the second-order moment tensor",
    "I2": "Second principal invariant of the second-order moment tensor",
    "I3": "Determinant of the second-order moment tensor",
    "F2": "Sum of squared second-order moment tensor entries",
    "F3": "Sum of squared third-order moment tensor entries",
}
_DESCRIPTIONS = {
    "firstorder_Mean": "Arithmetic mean of the intensities in the ROI.",
    "firstorder_TotalEnergy": "Sum of squared shifted intensities scaled by voxel volume.",
    "firstorder_Entropy": "Shannon entropy of the discretized intensity histogram.",
    "firstorder_Uniformity": "Sum of squared probabilities in the intensity histogram.",
    "glcm_Contrast": "Mean squared gray-level difference between paired voxels.",
    "glcm_MCC": "Maximal correlation coefficient of the gray-level co-occurrence matrix.",
    "shape_Maximum2DDiameterSlice": "Largest in-plane diameter across slices.",
    "shape_Maximum2DDiameterColumn": "Largest diameter in a plane of constant column index.",
    "shape_Maximum2DDiameterRow": "Largest diameter in a plane of constant row index.",
    "shape2D_MeshSurface": "Area enclosed by the ROI contour.",
    "shape2D_PixelSurface": "Number of ROI pixels multiplied by pixel area.",
    "shape2D_Perimeter": "Length of the ROI contour.",
    "shape2D_PerimeterSurfaceRatio": "Contour length divided by the enclosed area.",
    "shape2D_Sphericity": "Circumference of an equal-area circle divided by the ROI perimeter.",
    "shape2D_MaximumDiameter": "Largest distance between two ROI contour vertices.",
    "shape2D_MajorAxisLength": "Length of the major principal axis of the planar ROI.",
    "shape2D_MinorAxisLength": "Length of the minor principal axis of the planar ROI.",
    "shape2D_Elongation": "Ratio of minor to major principal axis lengths in the plane.",
}


@cache
def _catalog() -> dict[str, FeatureSpec]:
    specs = (FeatureSpec(*row) for row in _native.feature_catalog())
    return {spec.key: spec for spec in specs}


def feature_info(key: str) -> FeatureSpec:
    """Look up one selectable name, e.g. ``feature_info("glcm_Contrast")``."""
    try:
        return _catalog()[key]
    except (KeyError, TypeError):
        raise InvalidInputError(f"unknown feature {key!r}, see list_features()") from None


def feature_catalog(
    *families: str, mode: Literal["roi", "voxel"] = "roi", ndim: int | None = None
) -> dict[str, FeatureSpec]:
    """Get definitions keyed in the same order as list_features with the same filters."""
    names = list_features(*families, mode=mode, ndim=ndim)
    catalog = _catalog()
    return {name: catalog[name] for name in names}
