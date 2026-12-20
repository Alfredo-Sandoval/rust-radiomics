"""Feature selection and extraction settings for the CPU runtime."""

from collections.abc import Mapping
from dataclasses import dataclass, replace
from typing import Literal, Self, TypedDict, Unpack, cast

from rustradiomics import _native
from rustradiomics.errors import InvalidInputError


def list_features(
    *families: str, mode: Literal["roi", "voxel"] = "roi", ndim: int | None = None
) -> tuple[str, ...]:
    """Return selectable names in catalog order for the requested mode and NumPy rank."""
    if mode not in ("roi", "voxel"):
        raise InvalidInputError("mode must be 'roi' or 'voxel'")
    if ndim is not None and (type(ndim) is not int or ndim not in (2, 3)):
        raise InvalidInputError("ndim must be 2, 3 or None")
    return tuple(_native.list_features(families, mode, ndim))


FEATURES = list_features()
DEFAULT_FEATURES = tuple(_native.default_features())


type DirectionalAggregation = Literal[
    "native",
    "2d_average",
    "2d_slice_merge",
    "2.5d_direction_merge",
    "2.5d_merge",
    "3d_average",
    "3d_merge",
]
type MatrixAggregation = Literal["native", "2d_average", "2.5d_merge", "3d"]
type CovarianceDivisor = Literal["n-1", "n"]
type EllipsoidArea = Literal["ibsi-series", "exact"]
type Kurtosis = Literal["excess", "raw"]
type ZeroVarianceMoments = Literal["zero", "nan"]
type NgtdmSingularCases = Literal["ibsi-caps", "unadjusted"]
type NeighborhoodSupport = Literal["closed-radius", "distances"]
type BinOrigin = Literal["resegment-or-minimum", "zero-lattice"]
type ConstantRoiBin = Literal["first", "middle"]
type MaskExtrapolation = Literal["zero", "nearest"]
type SplineBoundary = Literal["nearest", "mirror"]


class BinningOptions(TypedDict, total=False):
    bin_width: float
    bin_count: int | None
    bin_anchor: float | None
    max_gray_levels: int | None
    ivh_bin_width: float | None
    ivh_bin_count: int | None
    ivh_intensity_range: tuple[float, float] | None


class PreprocessingOptions(TypedDict, total=False):
    normalize: bool
    normalize_scale: float
    remove_outliers: float | None
    resegment_range: tuple[float, ...] | None
    resegment_mode: Literal["absolute", "relative", "sigma"]
    resegment_outlier_sigma: float | None
    resegment_shape: bool
    voxel_array_shift: float


class TextureOptions(TypedDict, total=False):
    distances: tuple[int, ...]
    symmetrical_glcm: bool
    gldm_alpha: int
    force2d_axis: int | None
    slice_axis: int
    neighborhood_radius: int


class VoxelOptions(TypedDict, total=False):
    kernel_radius: int
    masked_kernel: bool
    scratch_mib: int


class AggregationOptions(TypedDict, total=False):
    glcm_aggregation: DirectionalAggregation
    glrlm_aggregation: DirectionalAggregation
    glszm_aggregation: MatrixAggregation
    gldzm_aggregation: MatrixAggregation
    ngtdm_aggregation: MatrixAggregation
    gldm_aggregation: MatrixAggregation


class ConventionOptions(TypedDict, total=False):
    covariance_divisor: CovarianceDivisor
    ellipsoid_area: EllipsoidArea
    kurtosis: Kurtosis
    zero_variance_moments: ZeroVarianceMoments
    ngtdm_singular_cases: NgtdmSingularCases
    neighborhood_support: NeighborhoodSupport
    bin_origin: BinOrigin
    constant_roi_bin: ConstantRoiBin
    mask_extrapolation: MaskExtrapolation
    spline_boundary: SplineBoundary


class SettingsOverrides(
    BinningOptions,
    PreprocessingOptions,
    TextureOptions,
    VoxelOptions,
    AggregationOptions,
    ConventionOptions,
    total=False,
):
    label: int
    features: tuple[str, ...]


def _group_values(name: str, group: object, keys: frozenset[str]) -> Mapping[str, object]:
    if not isinstance(group, Mapping):
        raise InvalidInputError(f"{name} must be a mapping")
    values = cast("Mapping[str, object]", group)
    for key in values:
        if key not in keys:
            raise InvalidInputError(f"unknown {name} setting: {key!r}")
    return values


@dataclass(frozen=True)
class Settings:
    """Feature selection and preprocessing options for one extraction."""

    gldm_alpha: int = 0
    bin_width: float = 25.0
    bin_count: int | None = None
    normalize: bool = False
    normalize_scale: float = 1.0
    remove_outliers: float | None = None
    resegment_range: tuple[float, ...] | None = None
    resegment_mode: Literal["absolute", "relative", "sigma"] = "absolute"
    resegment_shape: bool = False
    label: int = 1
    distances: tuple[int, ...] = (1,)
    symmetrical_glcm: bool = True
    force2d_axis: int | None = None
    masked_kernel: bool = True
    kernel_radius: int = 1
    voxel_array_shift: float = 0.0
    scratch_mib: int = 64
    max_gray_levels: int | None = None
    features: tuple[str, ...] = DEFAULT_FEATURES
    bin_anchor: float | None = None
    resegment_outlier_sigma: float | None = None
    covariance_divisor: CovarianceDivisor = "n-1"
    ellipsoid_area: EllipsoidArea = "ibsi-series"
    kurtosis: Kurtosis = "excess"
    zero_variance_moments: ZeroVarianceMoments = "zero"
    ngtdm_singular_cases: NgtdmSingularCases = "ibsi-caps"
    neighborhood_support: NeighborhoodSupport = "closed-radius"
    bin_origin: BinOrigin = "resegment-or-minimum"
    constant_roi_bin: ConstantRoiBin = "first"
    mask_extrapolation: MaskExtrapolation = "zero"
    spline_boundary: SplineBoundary = "nearest"
    glcm_aggregation: DirectionalAggregation = "native"
    glrlm_aggregation: DirectionalAggregation = "native"
    glszm_aggregation: MatrixAggregation = "native"
    gldzm_aggregation: MatrixAggregation = "native"
    ngtdm_aggregation: MatrixAggregation = "native"
    gldm_aggregation: MatrixAggregation = "native"
    slice_axis: int = 0
    neighborhood_radius: int = 1
    ivh_bin_width: float | None = None
    ivh_bin_count: int | None = None
    ivh_intensity_range: tuple[float, float] | None = None

    @classmethod
    def pyradiomics_conventions(cls, **overrides: Unpack[SettingsOverrides]) -> Self:
        """Start with the Rust PyRadiomics preset, then apply any explicit settings."""
        values = _native.pyradiomics_conventions()
        values.update(overrides)
        return cls(**values)

    def with_groups(
        self,
        *,
        binning: BinningOptions | None = None,
        preprocessing: PreprocessingOptions | None = None,
        texture: TextureOptions | None = None,
        voxel: VoxelOptions | None = None,
        aggregation: AggregationOptions | None = None,
        conventions: ConventionOptions | None = None,
    ) -> Self:
        """Return a copy updated by group, preserving every unspecified field.

        Use the same field names as the flat constructor, for example
        ``Settings(label=2).with_groups(binning={"bin_count": 32}, voxel={"kernel_radius": 2})``.
        """
        updates: dict[str, object] = {}
        for name, group, schema in (
            ("binning", binning, BinningOptions),
            ("preprocessing", preprocessing, PreprocessingOptions),
            ("texture", texture, TextureOptions),
            ("voxel", voxel, VoxelOptions),
            ("aggregation", aggregation, AggregationOptions),
            ("conventions", conventions, ConventionOptions),
        ):
            if group is not None:
                updates.update(_group_values(name, group, schema.__optional_keys__))
        return replace(self, **updates)

    def validate(self, ndim: int) -> None:
        """Validate these settings for an image with the given NumPy rank."""
        _native.validate_settings(self, ndim)
