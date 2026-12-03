"""``rustradiomics.ndimage`` labeling and object extents against ``scipy.ndimage``."""

from __future__ import annotations

import importlib
from typing import Protocol, cast

import numpy as np
import pytest
from numpy.typing import ArrayLike, NDArray
from rustradiomics.errors import InvalidInputError
from rustradiomics.ndimage._measurements import find_objects, label

type Objects = list[tuple[slice, ...] | None]


class Scipy(Protocol):
    """The part of ``scipy.ndimage`` these tests call, which SciPy ships without stubs."""

    def generate_binary_structure(self, rank: int, connectivity: int) -> NDArray[np.bool_]: ...
    def label(
        self, input: ArrayLike, structure: ArrayLike | None = None
    ) -> tuple[NDArray[np.int32], int]: ...
    def find_objects(self, input: ArrayLike, max_label: int = 0) -> Objects: ...


ndimage = cast(Scipy, importlib.import_module("scipy.ndimage"))

SHAPES = [(97,), (37, 41), (300, 200), (17, 19, 23), (64, 40, 36)]
DENSITIES = [0.15, 0.3, 0.45, 0.6]
CASES = [(shape, c) for shape in SHAPES for c in range(1, len(shape) + 1)]


def random_mask(shape: tuple[int, ...], density: float, seed: int) -> NDArray[np.bool_]:
    return np.random.default_rng(seed).random(shape) < density


@pytest.mark.parametrize("density", DENSITIES)
@pytest.mark.parametrize(("shape", "connectivity"), CASES)
def test_label_matches_scipy(shape: tuple[int, ...], connectivity: int, density: float) -> None:
    mask = random_mask(shape, density, seed=len(shape) * 10 + connectivity)
    structure = ndimage.generate_binary_structure(len(shape), connectivity)
    expected, count = ndimage.label(mask, structure)
    labels, found = label(mask, structure)
    assert found == count
    assert labels.dtype == np.int32
    np.testing.assert_array_equal(labels, expected)


@pytest.mark.parametrize("shape", [(33,), (21, 25), (9, 11, 13)])
def test_label_degenerate_inputs(shape: tuple[int, ...]) -> None:
    single = np.zeros(shape, dtype=bool)
    single[tuple(s // 2 for s in shape)] = True
    for mask in (np.zeros(shape, bool), np.ones(shape, bool), single, np.zeros((0, *shape), bool)):
        expected, count = ndimage.label(mask)
        labels, found = label(mask)
        assert found == count
        np.testing.assert_array_equal(labels, expected)


def test_label_default_structure_and_full_ones() -> None:
    mask = random_mask((20, 22, 24), 0.35, seed=3)
    np.testing.assert_array_equal(label(mask)[0], ndimage.label(mask)[0])
    ones = np.ones((3, 3, 3))
    np.testing.assert_array_equal(label(mask, ones)[0], ndimage.label(mask, ones)[0])


def test_label_nonzero_values_and_layouts() -> None:
    values = np.random.default_rng(5).integers(-2, 3, size=(18, 20, 22))
    for array in (
        values,
        values.astype(np.float32),
        values.astype(np.uint8),
        np.asfortranarray(values),
        values[::2, 1:, ::-1],
        values.transpose(2, 0, 1),
    ):
        expected, count = ndimage.label(array)
        labels, found = label(array)
        assert found == count
        np.testing.assert_array_equal(labels, expected)


def test_label_output_dtype() -> None:
    mask = random_mask((10, 12), 0.5, seed=1)
    assert label(mask, output=np.int32)[0].dtype == np.int32
    with pytest.raises(InvalidInputError):
        label(mask, output=np.dtype(np.uint8))  # pyright: ignore[reportArgumentType]


def random_labels(shape: tuple[int, ...], count: int, seed: int) -> NDArray[np.int32]:
    rng = np.random.default_rng(seed)
    labels = rng.integers(-3, count + 1, size=shape).astype(np.int32)
    labels[rng.random(shape) < 0.7] = 0
    return labels


@pytest.mark.parametrize("shape", [(40,), (30, 28), (25, 22, 20)])
@pytest.mark.parametrize("count", [1, 7, 120])
@pytest.mark.parametrize("max_label", [0, 3, 200])
def test_find_objects_matches_scipy(shape: tuple[int, ...], count: int, max_label: int) -> None:
    labels = random_labels(shape, count, seed=count)
    assert find_objects(labels, max_label) == ndimage.find_objects(labels, max_label)


def test_find_objects_views_and_dtypes() -> None:
    labels = random_labels((30, 28, 26), 60, seed=2)
    for array in (
        labels[3:20, 2:, ::2],
        labels.transpose(2, 0, 1),
        np.asfortranarray(labels),
        labels.astype(np.int64),
        np.abs(labels).astype(np.uint16),
    ):
        assert find_objects(array) == ndimage.find_objects(array)
    flags = labels > 0
    assert find_objects(flags, 1) == ndimage.find_objects(flags, 1)
    empty = np.zeros((4, 4), np.int32)
    assert find_objects(empty) == ndimage.find_objects(empty) == []
    assert find_objects(empty, 3) == ndimage.find_objects(empty, 3)


@pytest.mark.parametrize("shape", [(0,), (0, 3), (0, 2, 2), (3, 0, 2)])
def test_find_objects_of_empty_inputs_match_scipy(shape: tuple[int, ...]) -> None:
    labels = np.zeros(shape, dtype=np.int32)
    assert find_objects(labels, max_label=2) == ndimage.find_objects(labels, max_label=2)
