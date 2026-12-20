"""Radiomics on the CPU. Array coordinates and spacing follow NumPy (z, y, x) order."""

from importlib.metadata import version

from rustradiomics import ndimage
from rustradiomics._batch import BatchCase, BatchFailure, extract_batch
from rustradiomics._catalog import FeatureSpec, feature_catalog, feature_info
from rustradiomics._results import Lesion, MapExport, Result
from rustradiomics._types import VoxelSink, VoxelSinkFactory
from rustradiomics._workflows import (
    export,
    export_files,
    extract,
    extract_files,
    extract_lesions,
    extract_lesions_files,
    label_lesions,
)
from rustradiomics.config.settings import FEATURES, Settings, list_features
from rustradiomics.config.spatial import IbsiInterpolation, ImageSettings, Interpolator
from rustradiomics.config.transforms import ImageType, TransformSettings

__version__ = version("rustradiomics")
__device__ = "cpu"

__all__ = [
    "BatchCase",
    "BatchFailure",
    "FEATURES",
    "FeatureSpec",
    "IbsiInterpolation",
    "ImageSettings",
    "ImageType",
    "Interpolator",
    "Lesion",
    "MapExport",
    "Result",
    "Settings",
    "TransformSettings",
    "VoxelSink",
    "VoxelSinkFactory",
    "__version__",
    "export",
    "export_files",
    "extract",
    "extract_batch",
    "extract_files",
    "extract_lesions",
    "extract_lesions_files",
    "feature_catalog",
    "feature_info",
    "label_lesions",
    "list_features",
    "ndimage",
]


def __dir__() -> list[str]:
    return sorted(__all__)
