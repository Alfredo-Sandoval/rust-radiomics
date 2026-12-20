"""Catalog entries are sourced from the Rust feature definitions."""

from dataclasses import FrozenInstanceError, fields

import pytest
import rustradiomics as rr
from rustradiomics.errors import InvalidInputError


def test_catalog_matches_discovery_defaults_and_ibsi_coverage() -> None:
    catalog = rr.feature_catalog()
    assert tuple(catalog) == rr.FEATURES
    assert tuple(k for k, spec in catalog.items() if spec.default) == rr.Settings().features
    assert sum(spec.ibsi_id is not None for spec in catalog.values()) == 174
    for key, spec in catalog.items():
        assert key == spec.key == f"{spec.family}_{spec.name}"
        assert spec == rr.feature_info(key)
        assert spec.description and ":sup:" not in spec.description
    assert rr.feature_info("firstorder_Mean") == rr.FeatureSpec(
        "firstorder", "Mean", True, "Q4LE", "Mean intensity", "intensity"
    )
    assert rr.feature_info("glcm_Contrast").ibsi_id == "ACUI"
    mcc = rr.feature_info("glcm_MCC")
    assert mcc.ibsi_id is None and "correlation" in mcc.description
    with pytest.raises(FrozenInstanceError):
        setattr(mcc, fields(mcc)[0].name, "other")
    catalog.clear()
    assert len(rr.feature_catalog()) == 200


def test_filtered_catalog_and_errors() -> None:
    catalog = rr.feature_catalog("shape", "glcm", mode="voxel", ndim=2)
    assert tuple(catalog) == rr.list_features("glcm")
    with pytest.raises(InvalidInputError, match="unknown feature"):
        rr.feature_info("original_glcm_Contrast")
    with pytest.raises(InvalidInputError, match="unknown feature families"):
        rr.feature_catalog("unknown")
