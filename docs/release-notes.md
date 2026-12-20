# Release notes

## Unreleased

**Batch extraction.** [Python](guide/python-api.md#batch-extraction) and
[Rust](guide/rust-api.md#batch-extraction) now expose `extract_batch` for ROI features
across cases with bounded parallelism. Python accepts case IDs or an iterable of pairs.
Use `on_error="collect"` to preserve failures alongside successful results.

**Feature discovery.** Python's `feature_info` and `feature_catalog` expose the Rust
definitions, including IBSI identifiers, titles and units, with short descriptions.

**Streaming types.** Type checkers now reject ROI sinks and calls that pass both
`sink` and `sink_factory`.

**Python configuration.** `Settings.pyradiomics_conventions()` selects the ten Rust
preset values and accepts keyword overrides. `Settings.with_groups` updates a copy by
topic. File extraction, per-lesion extraction and export accept `params=` with a YAML
path or parsed parameters. Passing explicit settings blocks alongside `params` raises
`InvalidInputError`.

**Image operations.** [`rustradiomics.ndimage`](guide/python-api.md#image-operations)
adds 12 standalone functions for interpolation, smoothing, morphology, measurements
and Euclidean distance. Interpolation defaults to cubic B-splines (`order=3`) and
supports `prefilter=False`. Orders 0 and 1 retain nearest-neighbor and linear behavior.
Rust exposes the kernels under `radiomics::ndimage`.

**Rust extraction builders.** [`ArrayExtraction` and `FileExtraction`](guide/rust-api.md#extraction-builders)
offer named options for the existing extraction functions.

**Connected lesions.** `extract_lesions` and `extract_lesions_files` split a mask label into
its connected lesions and return ROI features for each one, largest first. `min_voxels` and
`max_lesions` select the lesions to keep, and `label_lesions` returns the lesion map. The
Rust crate has the same functions with `LesionOptions`.

## 1.1.0

**New package name.** The Python package is now `rustradiomics`, imported with
`import rustradiomics`. Version 1.0.0 was published as `rustrad`. The functions, settings
and results are unchanged.

**Moment invariants.** The new `momentinvariant` family adds ten 3D ROI features: five
moments of the ROI shape and five of its intensity that do not change under translation,
rotation or uniform scaling, as defined in PySERA. The catalog now lists 200 names.

## 1.0.0 (2026-11-23)

`rustrad` measures the intensity, texture and shape of a region in a medical image, from
Python or Rust, on the CPU. It reads NIfTI and NRRD files or NumPy arrays, accepts
PyRadiomics feature names and parameter files, and follows IBSI definitions by default.
Its results are validated against the IBSI 1 and IBSI 2 reference values.

The wheels are for Apple silicon Macs with Python 3.13, 3.14 or 3.15. Download the one for
your Python version from the
[release page](https://github.com/Alfredo-Sandoval/rust-radiomics/releases/tag/v1.0.0)
and install it. For Python 3.13:

```sh
python -m pip install rustrad-1.0.0-cp313-cp313-macosx_11_0_arm64.whl
```

[Quick start](https://github.com/Alfredo-Sandoval/rust-radiomics/blob/v1.0.0/README.md#run) · [Feature catalog](https://github.com/Alfredo-Sandoval/rust-radiomics/blob/v1.0.0/docs/guide/features.md) · [Validation](https://github.com/Alfredo-Sandoval/rust-radiomics/blob/v1.0.0/docs/technical.md)
