from collections.abc import Callable, Mapping
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from types import MappingProxyType

import numpy as np
import pytest
import rustradiomics as rr
from rustradiomics import Settings, extract
from rustradiomics.config.parameters import (
    load_params,
    parse_params,
    settings_from_params,
)
from rustradiomics.errors import InvalidInputError

FILES = Path(__file__).resolve().parents[2] / "radiomics/tests/data/w8"


@pytest.mark.parametrize(
    ("ndim", "suffix", "spacing"),
    [(2, "nrrd", "[0.8, 1.2]"), (3, "nii.gz", "[1.5, 1.5, 2.0]")],
)
def test_file_workflows_use_yaml_or_parsed_parameters(
    tmp_path: Path, ndim: int, suffix: str, spacing: str
) -> None:
    image = FILES / f"synth{ndim}d_image.{suffix}"
    mask = FILES / f"synth{ndim}d_mask.{suffix}"
    path = tmp_path / "params.yaml"
    path.write_text(
        f"setting: {{binWidth: 7, resampledPixelSpacing: {spacing}, padDistance: 1}}\n"
        "featureClass: {firstorder: [Mean]}\n"
        "imageType: {Original: {}, Square: {}}\n"
    )
    parsed = parse_params(load_params(path), ndim=ndim)
    expected = rr.extract_files(
        image,
        mask,
        settings=parsed.settings,
        image_settings=parsed.image_settings,
        transforms=parsed.transforms,
    )
    assert rr.extract_files(image, mask, params=path) == expected
    assert rr.extract_files(image, mask, params=parsed) == expected
    assert len(expected.features) == 2
    assert expected.metadata["settings"]["bin_width"] == 7
    assert expected.metadata["settings"]["kurtosis"] == "excess"
    voxel = rr.extract_files(image, mask, params=str(path), mode="voxel", map_dtype="float32")
    assert all(values.dtype == np.float32 for values in voxel.features.values())
    assert voxel.features.keys() == expected.features.keys()
    lesions = rr.extract_lesions_files(image, mask, params=path, max_lesions=1)
    assert lesions == rr.extract_lesions_files(image, mask, params=parsed, max_lesions=1)
    assert lesions[0].result.features.keys() == expected.features.keys()
    saved = rr.export_files(image, mask, tmp_path / "maps", params=path)
    assert saved.maps.keys() == expected.features.keys()
    assert saved.metadata.get("image_geometry") == expected.metadata.get("image_geometry")
    assert saved.metadata["settings"] == expected.metadata["settings"]


def test_params_reject_conflicts_and_invalid_rank(tmp_path: Path) -> None:
    path = tmp_path / "params.yaml"
    with pytest.raises(InvalidInputError, match="params cannot be combined"):
        rr.extract_files("absent", "absent", params=path, settings=rr.Settings())
    with pytest.raises(InvalidInputError, match="params cannot be combined"):
        rr.extract_lesions_files("absent", "absent", params=path, image_settings=rr.ImageSettings())
    with pytest.raises(InvalidInputError, match="params cannot be combined"):
        rr.export_files(
            "absent", "absent", tmp_path, params=path, transforms=rr.TransformSettings()
        )
    with pytest.raises(InvalidInputError, match="missing params file"):
        rr.extract_files("absent", "absent", params=path)
    path.write_text("setting: {resampledPixelSpacing: [1, 1, 1]}\n")
    with pytest.raises(InvalidInputError, match="one value per image axis"):
        rr.extract_files(FILES / "synth2d_image.nrrd", "absent", params=path)


def test_export_cannot_overwrite_parameter_input(tmp_path: Path) -> None:
    path = tmp_path / "features.json"
    content = "featureClass: {firstorder: [Mean]}\n"
    path.write_text(content)
    with pytest.raises(InvalidInputError, match="output aliases an input"):
        rr.export_files(
            FILES / "synth2d_image.nrrd",
            FILES / "synth2d_mask.nrrd",
            tmp_path,
            params=path,
            overwrite=True,
        )
    assert path.read_text() == content


def test_load_parse_and_extract(tmp_path: Path) -> None:
    path = tmp_path / "params.yaml"
    path.write_text(
        "featureClass: {firstorder: [Mean]}\n"
        "setting: {<<: [{binCount: 4, normalize: no}, {binCount: 16}], label: 0x02}\n",
        encoding="utf-8",
    )
    params = load_params(path)
    assert list(params) == ["featureClass", "setting"]
    assert params == {
        "featureClass": {"firstorder": ["Mean"]},
        "setting": {"binCount": 4, "normalize": False, "label": 2},
    }
    parsed = parse_params(params, ndim=2)
    assert settings_from_params(params) == parsed.settings
    result = extract(
        np.array([[2, 8], [10, 16]]),
        np.array([[2, 1], [2, 1]]),
        settings=parsed.settings,
        spacing=(1.0, 1.0),
    )
    assert result.features == {"original_firstorder_Mean": 6.0}


def test_loader_preserves_plain_scalar_types(tmp_path: Path) -> None:
    path = tmp_path / "types.yaml"
    path.write_text(
        "names: &names ['on', null, 012, 1:02]\ncopy: *names\n"
        "date: 2025-06-04\ninstant: 2025-6-4 3:02:01.1234567 -5:30\n"
        "blob: !!binary YWJj\n",
        encoding="utf-8",
    )
    result = load_params(str(path))
    assert result["names"] == result["copy"] == ["on", None, 10, 62]
    assert result["date"] == date(2025, 6, 4)
    assert result["instant"] == datetime(
        2025, 6, 4, 3, 2, 1, 123456, tzinfo=timezone(-timedelta(hours=5, minutes=30))
    )
    assert result["blob"] == b"abc"


@pytest.mark.parametrize(
    ("contents", "message"),
    [
        (b"setting: [", "line 1"),
        (b"[]", "mapping"),
        (b"1: test", "keys must be strings"),
        (b"setting: {[a, b]: 2}", "unhashable"),
        (b"bad: \xff", "UTF-8"),
        (None, "missing params file"),
    ],
)
def test_invalid_parameter_file(tmp_path: Path, contents: bytes | None, message: str) -> None:
    path = tmp_path / "params.yaml"
    if contents is not None:
        path.write_bytes(contents)
    with pytest.raises(ValueError, match=message):
        load_params(path)


def test_overlay_preserves_base_ignores_unrelated_sections_and_defers_field_validation() -> None:
    base = Settings(force2d_axis=1, scratch_mib=23, ivh_bin_count=31)
    assert settings_from_params({"imageType": object()}, base=base) == base
    params = MappingProxyType(
        {
            "setting": MappingProxyType(
                {
                    "force2D": False,
                    "force2Ddimension": object(),
                    "distances": [1, 2],
                    "ivhIntensityRange": [-2, 4],
                }
            ),
            "featureClass": {"firstorder": ["Mean", "Range"]},
        }
    )
    result = settings_from_params(params, base=base)
    assert result == Settings(
        scratch_mib=23,
        ivh_bin_count=31,
        distances=(1, 2),
        ivh_intensity_range=(-2.0, 4.0),
        features=("firstorder_Mean", "firstorder_Range"),
    )
    assert base.force2d_axis == 1
    cases: list[tuple[str, str, object]] = [
        ("binCount", "bin_count", -1),
        ("kurtosis", "kurtosis", "other"),
    ]
    for key, field, value in cases:
        unvalidated = settings_from_params({"setting": {key: value}}, base=base)
        assert getattr(unvalidated, field) == value
        with pytest.raises(ValueError, match=field):
            unvalidated.validate(3)


@pytest.mark.parametrize(
    ("params", "message"),
    [
        ({"setting": {"binWidth": True}}, "must be a number"),
        ({"setting": {"symmetricalGLCM": 1}}, "must be a boolean"),
        ({"setting": {"ivhIntensityRange": [1]}}, "two bounds"),
        ({"setting": {"distances": [True]}}, "list of integers"),
        ({"setting": {"resegmentMode": "unknown"}}, "absolute, relative, sigma"),
        ({"setting": {"resampledPixelSpacing": [1, 1, 1]}}, "unsupported setting keys"),
        ({"featureClass": {"firstorder": []}}, "select at least one"),
        ({"featureClass": {"firstorder": ["Mean", 1]}}, "entries must be strings"),
    ],
)
def test_overlay_checks_parameter_types(params: Mapping[str, object], message: str) -> None:
    with pytest.raises(ValueError, match=message):
        settings_from_params(params)


def test_feature_selection_requires_a_list_before_serde_conversion() -> None:
    params = {"featureClass": {"firstorder": ("Mean",)}}
    parsers: tuple[Callable[[Mapping[str, object]], object], ...] = (
        settings_from_params,
        lambda p: parse_params(p, ndim=2),
    )
    for parse in parsers:
        with pytest.raises(ValueError, match="list feature names explicitly"):
            parse(params)
