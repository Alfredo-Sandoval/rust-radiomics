# Python API

Use `extract` or `extract_files` to compute ROI features or voxel maps. Use `export` or
`export_files` to write voxel maps to disk. Use `extract_lesions` or `extract_lesions_files`
to compute ROI features for each connected lesion of a mask label.

| Operation | Arrays | NIfTI/NRRD files | Result |
| --- | --- | --- | --- |
| ROI features | `extract(image, mask)` | `extract_files(image_path, mask_path)` | `Result[float]` |
| Voxel maps in memory | `extract(image, mask, mode="voxel")` | `extract_files(image_path, mask_path, mode="voxel")` | `Result[NDArray[np.float64]]` |
| Voxel maps on disk | `export(image, mask, output_dir)` | `export_files(image_path, mask_path, output_dir)` | `MapExport(report, maps, metadata)` |
| ROI features per connected lesion | `extract_lesions(image, mask)` | `extract_lesions_files(image_path, mask_path)` | `tuple[Lesion, ...]` |
| ROI features across cases | `extract_batch(cases)` | `extract_batch(cases)` | Ordered tuple or dict, one result per case |

All options are keyword-only.

- Every operation accepts `settings=` (`Settings`) and `transforms=` (`TransformSettings`).
  Both default to the 93 default features on the original image.
- Array operations accept `spacing=` in millimeters, in NumPy axis order.
- File operations read spacing from the image and accept `image_settings=` (`ImageSettings`)
  for resampling and mask correction. A [parameter file](parameters.md#from-python) or
  parsed `ExtractionParameters` passed as `params=` supplies all three settings blocks.
  Combining `params` with `settings`, `image_settings` or `transforms` raises `InvalidInputError`.
- Array `export` accepts `allow_synthetic_geometry=` to acknowledge its synthetic grid.
- Exports accept `overwrite=`, `scratch_dir=` and `max_scratch_mib=`.
- `extract` and `extract_files` accept `mode=` (`"roi"` or `"voxel"`) and `map_dtype=`
  (`"float64"` or `"float32"`). In voxel mode, optionally pass one of `sink` and
  `sink_factory`. The type hints enforce the same restrictions as the runtime.

## Signatures

```text
def extract(image, mask, *, settings=None, transforms=None, spacing=None,
            mode="roi", map_dtype="float64", sink=None, sink_factory=None) -> Result
def extract_files(image_path, mask_path, *, params=None, settings=None, image_settings=None,
                  transforms=None, mode="roi", map_dtype="float64",
                  sink=None, sink_factory=None) -> Result
def extract_batch(cases, *, settings=None, transforms=None, spacing=None,
                  image_settings=None, params=None, max_workers=1, on_error="raise")
def export(image, mask, output_dir, *, settings=None, transforms=None, spacing=None,
           allow_synthetic_geometry=False, overwrite=False, scratch_dir=None,
           max_scratch_mib=None) -> MapExport
def export_files(image_path, mask_path, output_dir, *, params=None, settings=None,
                 image_settings=None, transforms=None, overwrite=False,
                 scratch_dir=None, max_scratch_mib=None) -> MapExport
def extract_lesions(image, mask, *, settings=None, transforms=None, spacing=None,
                    min_voxels=1, max_lesions=None) -> tuple[Lesion, ...]
def extract_lesions_files(image_path, mask_path, *, params=None, settings=None,
                          image_settings=None, transforms=None, min_voxels=1,
                          max_lesions=None) -> tuple[Lesion, ...]
def label_lesions(mask, *, label=1, min_voxels=1, max_lesions=None) -> NDArray[np.int32]
def list_features(*families, mode="roi", ndim=None) -> tuple[str, ...]
def feature_info(key) -> FeatureSpec
def feature_catalog(*families, mode="roi", ndim=None) -> dict[str, FeatureSpec]
```

`image` and `mask` are NumPy arrays of any integer, boolean or floating dtype, with 2 or 3
axes. The `.pyi` stubs shipped with the package give the exact overloads, and `mode` and
`map_dtype` select the return type for static type checkers.

## Example

```python
from rustradiomics import Settings, extract, extract_files, export_files

settings = Settings(label=2, features=("firstorder_Mean", "glcm_Contrast"))

roi = extract(image, mask, spacing=(3.0, 1.0, 1.0), settings=settings)
mean = roi.features["original_firstorder_Mean"]  # float

voxel = extract_files("image.nii.gz", "mask.nii.gz", settings=settings, mode="voxel")
mean_map = voxel.features["original_firstorder_Mean"]  # float64 NumPy array

saved = export_files("image.nii.gz", "mask.nii.gz", "outputs/maps", settings=settings)
saved.report                            # pathlib.Path to features.json
saved.maps["original_firstorder_Mean"]  # pathlib.Path to a float32 NIfTI
saved.metadata["settings"]              # effective extraction settings
```

To use a YAML parameter file, call
`extract_files("image.nii.gz", "mask.nii.gz", params="params.yaml")`.
The file reader infers the rank and applies the file's feature, spatial and transform
settings. The default conventions remain IBSI. To select the PyRadiomics preset
programmatically, use `Settings.pyradiomics_conventions(features=("glcm_Contrast",))`.
Both presets support [grouped updates](parameters.md#grouped-settings) with `with_groups`.

## Batch extraction

`extract_batch` computes ROI scalars for independent cases. A mapping with
nonempty string IDs returns a dict keyed by the same IDs. A list, tuple or generator
returns a tuple. Both preserve input order, including repeated image and mask pairs.

```python
from pathlib import Path
import rustradiomics as rr

data = Path("crates/radiomics/tests/data/w8")
cases = {
    "volume": (data / "synth3d_image.nii.gz", data / "synth3d_mask.nii.gz"),
    "slice": (data / "synth2d_image.nrrd", data / "synth2d_mask.nrrd"),
}
settings = rr.Settings(features=("firstorder_Mean", "glcm_Contrast"))
results = rr.extract_batch(cases, settings=settings, max_workers=2, on_error="collect")
for case_id, item in results.items():
    if isinstance(item, rr.BatchFailure):
        print(case_id, item.error_type, item.message)
    else:
        print(case_id, item.features["original_firstorder_Mean"])
```

- Use two paths or two NumPy arrays per case. For arrays, a third item
  `(image, mask, spacing)` overrides the shared `spacing=` in array axis order.
  Omitted spacing follows `extract` and warns before assuming 1 mm.
- File inputs read their own geometry. Use `params=` or `image_settings=` only with
  file cases. A YAML path is loaded once and parsed separately for each image rank.
  For mixed path and array inputs, give each array pair its own spacing.
- `max_workers` limits concurrent cases and generator read-ahead. It defaults to 1.
  Each active case needs its own working memory. Rayon threads inside each
  extraction share a pool configured by `RAYON_NUM_THREADS`.
- `on_error="raise"` propagates the first failed case in input order with a note giving
  its zero-based index and optional ID. Running workers finish before the call returns.
  `on_error="collect"` stores a `BatchFailure(index, case_id, error_type, message)`
  in that case's position and continues. Invalid batch options, unreadable shared
  YAML and memory exhaustion still raise.

For voxel maps, use `extract`, `extract_files` or an exporter for each case.

## Results

Extraction returns `Result(features, metadata)`. Keys are `<image>_<family>_<name>`, such
as `original_firstorder_Mean`. ROI values are Python floats. Undefined values are NaN, and
infinities keep their sign. `metadata["feature_validity"]` counts finite, zero, NaN,
infinite and excluded samples per feature. `metadata` also records the effective settings
and transforms, `device` (`"cpu"`), `precision` (`"float64"`), the array dtype and shape,
and, for files, the source and processed geometry.

In-memory voxel maps are NumPy arrays on the source grid, zero outside the ROI. They are
float64 by default. Pass `map_dtype="float32"` to retain float32 maps with half the storage.
The values are the same in both cases, because maps hold the float32 samples that the
engine delivers. Saved NIfTI maps and streamed batches are float32. Use `export` or a sink
instead of retaining every map of a large image.

Exports return `MapExport(report, maps, metadata)`. `report` is the absolute path to the
schema-2 `features.json`, and `maps` maps each output name to the absolute path of its
float32 NIfTI under `<output_dir>/maps`. Map files carry the image-type prefix, for example
`wavelet-LLH_glcm_Contrast`. `export` and `export_files` always write voxel maps. For ROI
values, use `Result.features`.

## Geometry

File operations preserve the processed image's physical geometry. For arrays, pass
`spacing` in NumPy axis order, `(z, y, x)` for a conventional 3D image loaded with
SimpleITK. Omitted spacing emits a warning and assumes 1 mm on every axis. Array `export`
has no source origin or direction. It writes a zero origin and an identity direction and
warns unless `allow_synthetic_geometry=True`. Use `export_files` for scanner-aligned maps.

## Feature selection

```python
from rustradiomics import Settings, list_features

settings = Settings(features=list_features("firstorder", "glcm"))
voxel_names = list_features(mode="voxel", ndim=3)
```

`list_features` returns catalog names in catalog order, filtered by family, mode and
optional input rank. It does not change the 93-feature default. Unknown family names raise
`InvalidInputError`. Use `feature_catalog` with the same filters for metadata, or
`feature_info("glcm_Contrast")` for one definition. See [Features](features.md) for examples.

## Derived images

```python
from rustradiomics import ImageType, Settings, TransformSettings, export_files
from rustradiomics.config.transforms import WaveletSettings

result = export_files(
    "image.nii.gz", "mask.nii.gz", "outputs/maps",
    settings=Settings(features=("firstorder_Mean", "glcm_Contrast")),
    transforms=TransformSettings(
        image_types=(ImageType.ORIGINAL, ImageType.WAVELET),
        wavelet=WaveletSettings(level=1),
    ),
)
# result.maps keys: original_glcm_Contrast, wavelet-LLH_glcm_Contrast, ...
```

[Parameters](parameters.md#image-types) lists all 16 image types and their options.

## Connected lesions

A mask label can hold several separate lesions. `extract_lesions` and
`extract_lesions_files` split the label into connected lesions and extract each one as
its own ROI:

```python
from rustradiomics import extract_lesions_files

lesions = extract_lesions_files(
    "image.nii.gz", "mask.nii.gz", settings=settings, min_voxels=10, max_lesions=5,
)
for lesion in lesions:
    lesion.index, lesion.voxels  # 1 is the largest lesion; size in voxels
    lesion.lower, lesion.upper   # array index bounds per axis, upper exclusive
    lesion.result.features["original_firstorder_Mean"]
```

Voxels that touch by a face, an edge or a corner belong to one lesion, as in PySERA.
Lesions are ordered by voxel count, largest first. `min_voxels` drops smaller lesions,
then `max_lesions` keeps the largest ones. Each `lesion.result` is the `Result` that
`extract` returns for a mask holding only that lesion. The file function splits the label
on the processed grid, after any resampling. Both functions return ROI features. For
voxel maps of one lesion, number the lesions with `label_lesions(mask)` and pass that map
as the mask with `Settings(label=k)`.

## Image operations

`rustradiomics.ndimage` works on NumPy arrays independently of feature extraction.
It implements the following subset of `scipy.ndimage` 1.18. SciPy is used only in
the comparison tests.

```python
import numpy as np
from rustradiomics import ndimage as ndi

image = np.arange(9, dtype=np.float32).reshape(3, 3)
mask = np.eye(3, dtype=np.uint8)
coordinates = [[0.5, 1.0], [0.5, 1.0]]
samples = ndi.map_coordinates(image, coordinates, order=1)  # [2.0, 4.0]
labels = ndi.affine_transform(mask, np.eye(2), order=0)
components, count = ndi.label(labels)  # three face-connected components
distances = ndi.distance_transform_edt(mask, sampling=(2.0, 1.0))
```

| Functions | Supported options and limits |
| --- | --- |
| `map_coordinates`, `affine_transform` | Nearest neighbor (`order=0`), linear (`order=1`) or cubic B-spline (`order=3`, default). Modes are `constant` and `nearest`. `output` accepts an integer, float32 or float64 dtype. |
| `gaussian_filter1d` | Smoothing with `order=0`, all boundary modes, optional radius and output dtype or array |
| `generate_binary_structure` | Connectivity 1 joins face neighbors. Connectivity equal to the rank includes corners. |
| `binary_erosion`, `binary_dilation`, `binary_opening`, `binary_fill_holes`, `binary_propagation` | Default or generated connectivity structures, origin 0 and a newly allocated boolean array |
| `label`, `find_objects` | `label` returns an int32 array and count. `find_objects` returns bounding slices or `None` for a missing label. |
| `distance_transform_edt` | Finite scalar or per-axis sampling, float64 distances and optional int32 nearest-background indices |

Cubic interpolation computes float64 spline coefficients first. With `mode="nearest"`
the prefilter extends each edge by 12 samples. The coefficient grid is limited to
one quarter of physical RAM where available. Use `prefilter=False` to sample existing
coefficients. Orders 0 and 1 ignore `prefilter`. Other orders raise `InvalidInputError`.
Integer images keep their dtype by default. Pass `output=np.float32` or
`output=np.float64` to keep fractions. Use `order=0` for discrete mask labels.

`ndi.label` treats all nonzero values as foreground and numbers components in scan
order, using face connectivity by default. `label_lesions` selects one mask label,
includes corner neighbors and numbers lesions by size. On the diagonal mask above,
`label_lesions(mask)` assigns all three foreground pixels to one lesion.

## Streaming voxel batches

To consume voxel results as they are computed, pass `mode="voxel"` and a sink:

```python
def consume(centers, features):
    # centers: int32 (batch, ndim) in NumPy axis order
    # features: name -> float32 (batch,)
    ...

result = extract(image, mask, spacing=(3.0, 1.0, 1.0), mode="voxel", sink=consume)
```

The arrays are borrowed for the duration of the call, so copy any you keep. The returned
`features` is empty, and `metadata` still holds the validity counts.

To own resources per derived image, pass `sink_factory=` instead. It is a callable that
takes the image name and returns a context manager. The context is entered before the
first batch of that image and exited after its last batch, including after an error:

```python
import contextlib

@contextlib.contextmanager
def per_image(name):
    print("open", name)
    yield consume          # a truthy sink receives the batches
    print("close", name)   # flush or release the image's storage here

extract(image, mask, spacing=(3.0, 1.0, 1.0), mode="voxel", sink_factory=per_image,
        transforms=TransformSettings(image_types=(ImageType.ORIGINAL, ImageType.SQUARE)))
```

If the context yields `None` or another falsey value, that image's maps are retained and
returned in `features`, and the other images are streamed. Supply at most one of `sink` and
`sink_factory`. If a context manager suppresses an error raised during a batch, the
original error still propagates, because the image has no completed result.

## Errors

| Exception | Raised for |
| --- | --- |
| `InvalidInputError` (a `ValueError`) | Invalid inputs, settings, parameter files or unsupported options |
| `ModelExecutionError` (a `RuntimeError`) | A numerical or execution refusal |
| `MissingDependencyError` (an `ImportError`) | An unavailable optional capability |
| `MemoryError` | A requested allocation that exceeds its budget or the addressable index range |
| `OSError` | File-system failures |

The first three live in `rustradiomics.errors`. `TransformSettings`, `ImageSettings` and
`IbsiInterpolation` validate when they are constructed. `Settings` validates when
extraction starts, and `settings.validate(ndim)` checks it earlier:

```python
Settings(bin_width=-1).validate(3)   # raises InvalidInputError
```
