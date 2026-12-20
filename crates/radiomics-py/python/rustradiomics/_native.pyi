from collections.abc import Mapping, Sequence
from os import PathLike

import numpy as np
from numpy.typing import NDArray

from rustradiomics._types import (
    ExecutionMetadata,
    HostArray,
    MapDtype,
    VoxelArray,
    VoxelSink,
    VoxelSinkFactory,
)
from rustradiomics.config.settings import Settings, SettingsOverrides
from rustradiomics.config.spatial import ImageSettings
from rustradiomics.config.transforms import TransformSettings

def default_features() -> list[str]: ...
def feature_catalog() -> list[tuple[str, str, bool, str | None, str | None, str | None]]: ...
def list_features(families: Sequence[str], mode: str, ndim: int | None = None) -> list[str]: ...
def validate_settings(obj: Settings, ndim: int) -> None: ...
def validate_block(class_name: str, obj: object) -> None: ...
def image_ndim(path: str | PathLike[str]) -> int: ...
def pyradiomics_conventions() -> SettingsOverrides: ...
def load_params(path: str | PathLike[str]) -> dict[str, object]: ...
def settings_from_params(params: Mapping[str, object]) -> dict[str, object]: ...
def parse_params(
    params: Mapping[str, object], ndim: int
) -> tuple[dict[str, object], dict[str, object], dict[str, object]]: ...
def extract(
    image: HostArray,
    mask: HostArray,
    settings: Settings,
    transforms: TransformSettings,
    spacing: Sequence[float] | None,
    voxel: bool,
    map_dtype: MapDtype,
    sink: VoxelSink | None = None,
    sink_factory: VoxelSinkFactory | None = None,
) -> tuple[dict[str, float | VoxelArray], ExecutionMetadata]: ...
def extract_files(
    image_path: str | PathLike[str],
    mask_path: str | PathLike[str],
    settings: Settings,
    image_settings: ImageSettings,
    transforms: TransformSettings,
    voxel: bool,
    map_dtype: MapDtype,
    sink: VoxelSink | None = None,
    sink_factory: VoxelSinkFactory | None = None,
) -> tuple[dict[str, float | VoxelArray], ExecutionMetadata]: ...
def label_lesions(
    mask: HostArray, label: int, min_voxels: int, max_lesions: int | None
) -> NDArray[np.int32]: ...
def extract_lesions(
    image: HostArray,
    mask: HostArray,
    settings: Settings,
    transforms: TransformSettings,
    spacing: Sequence[float] | None,
    min_voxels: int,
    max_lesions: int | None,
) -> list[
    tuple[int, int, list[int], list[int], dict[str, float], ExecutionMetadata]
]: ...
def extract_lesions_files(
    image_path: str | PathLike[str],
    mask_path: str | PathLike[str],
    settings: Settings,
    image_settings: ImageSettings,
    transforms: TransformSettings,
    min_voxels: int,
    max_lesions: int | None,
) -> list[
    tuple[int, int, list[int], list[int], dict[str, float], ExecutionMetadata]
]: ...
def export(
    image: HostArray,
    mask: HostArray,
    output_dir: str | PathLike[str],
    settings: Settings,
    transforms: TransformSettings,
    spacing: Sequence[float] | None,
    allow_synthetic_geometry: bool,
    overwrite: bool,
    scratch_dir: str | PathLike[str] | None,
    max_scratch_mib: int | None,
) -> tuple[str, dict[str, str], ExecutionMetadata]: ...
def export_files(
    image_path: str | PathLike[str],
    mask_path: str | PathLike[str],
    output_dir: str | PathLike[str],
    settings: Settings,
    image_settings: ImageSettings,
    transforms: TransformSettings,
    overwrite: bool,
    scratch_dir: str | PathLike[str] | None,
    max_scratch_mib: int | None,
    params_path: str | PathLike[str] | None = None,
) -> tuple[str, dict[str, str], ExecutionMetadata]: ...

# ndimage: measurements and morphology
def ndimage_label(input: HostArray, connectivity: int) -> tuple[NDArray[np.int32], int]: ...
def ndimage_find_objects(input: HostArray, max_label: int) -> list[tuple[slice, ...] | None]: ...
def ndimage_binary_erosion(
    input: HostArray,
    connectivity: int,
    iterations: int,
    mask: HostArray | None,
    border_value: bool,
) -> NDArray[np.bool_]: ...
def ndimage_binary_dilation(
    input: HostArray,
    connectivity: int,
    iterations: int,
    mask: HostArray | None,
    border_value: bool,
) -> NDArray[np.bool_]: ...
def ndimage_binary_opening(
    input: HostArray,
    connectivity: int,
    iterations: int,
    mask: HostArray | None,
    border_value: bool,
) -> NDArray[np.bool_]: ...
def ndimage_binary_propagation(
    input: HostArray,
    connectivity: int,
    mask: HostArray | None,
    border_value: bool,
) -> NDArray[np.bool_]: ...
def ndimage_binary_fill_holes(input: HostArray, connectivity: int) -> NDArray[np.bool_]: ...

# ndimage: interpolation
def ndimage_map_coordinates(
    input: HostArray,
    coordinates: NDArray[np.float64],
    dtype: np.dtype[np.generic],
    order: int,
    mode: str,
    cval: float,
    prefilter: bool,
) -> HostArray: ...
def ndimage_affine_transform(
    input: HostArray,
    matrix: NDArray[np.float64],
    offset: NDArray[np.float64],
    output_shape: Sequence[int],
    dtype: np.dtype[np.generic],
    order: int,
    mode: str,
    cval: float,
    prefilter: bool,
) -> HostArray: ...

# ndimage: distance and filters
def ndimage_distance_transform_edt(
    input: HostArray,
    sampling: Sequence[float] | None,
    return_distances: bool,
    return_indices: bool,
) -> tuple[NDArray[np.float64] | None, NDArray[np.int32] | None]: ...
def ndimage_correlate1d(
    input: HostArray,
    weights: NDArray[np.float64],
    axis: int,
    mode: str,
    cval: float,
    dtype: np.dtype[np.generic],
) -> HostArray: ...
