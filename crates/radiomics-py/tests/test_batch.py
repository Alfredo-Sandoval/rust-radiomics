"""Ordered multi-case extraction with bounded parallelism."""

from collections.abc import Iterator
from pathlib import Path
from threading import Barrier
from typing import cast

import numpy as np
import pytest
import rustradiomics as rr
from rustradiomics import _batch
from rustradiomics._types import HostArray
from rustradiomics.config.parameters import load_params, parse_params
from rustradiomics.errors import InvalidInputError

DATA = Path(__file__).resolve().parents[2] / "radiomics/tests/data/w8"
FILES = {
    "three": (DATA / "synth3d_image.nii.gz", DATA / "synth3d_mask.nii.gz"),
    "two": (DATA / "synth2d_image.nrrd", DATA / "synth2d_mask.nrrd"),
}
SETTINGS = rr.Settings(features=("firstorder_Mean", "glcm_Contrast"))


@pytest.mark.parametrize("workers", [1, 2, 8])
def test_file_batch_preserves_ids_geometry_and_parameters(tmp_path: Path, workers: int) -> None:
    path = tmp_path / "params.yaml"
    path.write_text(
        "setting: {binWidth: 12, padDistance: 2}\n"
        "featureClass: {firstorder: [Mean]}\nimageType: {Square: {}}\n"
    )
    cases = {**FILES, "repeated": FILES["three"]}
    results = rr.extract_batch(cases, params=path, max_workers=workers)
    assert tuple(results) == tuple(cases)
    for name, (image, mask) in cases.items():
        assert results[name] == rr.extract_files(image, mask, params=path)
        assert results[name].metadata["settings"]["bin_width"] == 12
    parsed = parse_params(load_params(path), ndim=3)
    assert rr.extract_batch([FILES["three"]], params=parsed) == (results["three"],)


@pytest.mark.parametrize("workers", [1, 3])
def test_array_batch_spacing_and_generators(workers: int) -> None:
    image = np.arange(24).reshape(4, 6)
    mask = np.ones_like(image)
    default = (2.0, 3.0)
    custom = (1.5, 1.0)
    cases: list[rr.BatchCase] = [(image, mask), (image[:, ::-1], mask, custom)]
    transforms = rr.TransformSettings(image_types=(rr.ImageType.ORIGINAL, rr.ImageType.SQUARE))
    actual = rr.extract_batch(
        iter(cases),
        settings=SETTINGS,
        transforms=transforms,
        spacing=default,
        max_workers=workers,
    )
    assert actual == (
        rr.extract(image, mask, spacing=default, settings=SETTINGS, transforms=transforms),
        rr.extract(image[:, ::-1], mask, spacing=custom, settings=SETTINGS, transforms=transforms),
    )
    assert actual[1].metadata["spacing"] == custom
    assert rr.extract_batch([], max_workers=workers) == ()
    assert rr.extract_batch({}, max_workers=workers) == {}


def test_collect_failures_preserves_positions_and_valid_cases() -> None:
    cases = {"bad": ("absent.nii", "mask.nii"), **FILES}
    results = rr.extract_batch(cases, settings=SETTINGS, max_workers=2, on_error="collect")
    failure = results["bad"]
    assert isinstance(failure, rr.BatchFailure)
    assert (failure.index, failure.case_id, failure.error_type) == (0, "bad", "InvalidInputError")
    assert "absent.nii" in failure.message
    assert results["two"] == rr.extract_files(*FILES["two"], settings=SETTINGS)
    with pytest.raises(InvalidInputError) as error:
        rr.extract_batch(cases, settings=SETTINGS, max_workers=2)
    assert "extract_batch case 0 ('bad')" in error.value.__notes__


def test_batch_concurrency_and_bounded_read_ahead(monkeypatch: pytest.MonkeyPatch) -> None:
    barrier = Barrier(2, timeout=10)
    fetched: list[int] = []
    mask = np.ones((3, 3), dtype=np.uint8)

    def cases() -> Iterator[rr.BatchCase]:
        for i in range(6):
            fetched.append(i)
            yield np.full_like(mask, i), mask

    def compute(image: HostArray, mask: HostArray, **kwargs: object) -> rr.Result[float]:
        barrier.wait()
        if int(image[0, 0]) < 2:
            assert fetched == [0, 1]
        barrier.wait()
        return rr.extract(image, mask, spacing=(1, 1), settings=SETTINGS)

    monkeypatch.setattr(_batch, "extract", compute)
    results = rr.extract_batch(cases(), max_workers=2)
    assert [r.features["original_firstorder_Mean"] for r in results] == list(range(6))


def test_batch_validation_and_error_policy() -> None:
    image = np.arange(12).reshape(3, 4)
    cases = [(image, image)]
    for value in [0, -1, True, 1.5]:
        with pytest.raises(InvalidInputError, match="max_workers"):
            rr.extract_batch(cases, max_workers=cast(int, value))
    with pytest.raises(InvalidInputError, match="nonempty strings"):
        rr.extract_batch({"": FILES["two"]})
    with pytest.raises(InvalidInputError, match="params cannot"):
        rr.extract_batch(FILES, params="missing.yaml", settings=SETTINGS)
    with pytest.raises(InvalidInputError, match="file inputs"):
        rr.extract_batch(FILES, spacing=(1, 1))
    with pytest.raises(InvalidInputError, match="require file inputs"):
        rr.extract_batch(cases, image_settings=rr.ImageSettings())
    malformed = cast("list[rr.BatchCase]", [("one",), (image, "path"), "oops"])
    failures = rr.extract_batch(malformed, on_error="collect")
    for index, failure in enumerate(failures):
        assert isinstance(failure, rr.BatchFailure)
        assert failure.index == index and failure.case_id is None
