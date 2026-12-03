"""``rustradiomics.ndimage`` binary morphology against ``scipy.ndimage``."""

from __future__ import annotations

import importlib
from collections.abc import Callable
from typing import Protocol, cast

import numpy as np
import pytest
from numpy.typing import ArrayLike, NDArray
from rustradiomics.errors import InvalidInputError
from rustradiomics.ndimage._morphology import (
    binary_dilation,
    binary_erosion,
    binary_fill_holes,
    binary_opening,
    binary_propagation,
    generate_binary_structure,
)

type Morphology = Callable[..., NDArray[np.bool_]]


class Scipy(Protocol):
    """The part of ``scipy.ndimage`` these tests call, which SciPy ships without stubs."""

    def generate_binary_structure(self, rank: int, connectivity: int) -> NDArray[np.bool_]: ...
    def binary_erosion(
        self,
        input: ArrayLike,
        structure: ArrayLike | None = None,
        iterations: int = 1,
        mask: ArrayLike | None = None,
        output: None = None,
        border_value: int = 0,
        brute_force: bool = False,
    ) -> NDArray[np.bool_]: ...
    def binary_dilation(
        self,
        input: ArrayLike,
        structure: ArrayLike | None = None,
        iterations: int = 1,
        mask: ArrayLike | None = None,
        output: None = None,
        border_value: int = 0,
        brute_force: bool = False,
    ) -> NDArray[np.bool_]: ...
    def binary_opening(
        self,
        input: ArrayLike,
        structure: ArrayLike | None = None,
        iterations: int = 1,
        output: None = None,
        origin: int = 0,
        mask: ArrayLike | None = None,
        border_value: int = 0,
        brute_force: bool = False,
    ) -> NDArray[np.bool_]: ...
    def binary_propagation(
        self,
        input: ArrayLike,
        structure: ArrayLike | None = None,
        mask: ArrayLike | None = None,
        output: None = None,
        border_value: int = 0,
    ) -> NDArray[np.bool_]: ...
    def binary_fill_holes(
        self, input: ArrayLike, structure: ArrayLike | None = None
    ) -> NDArray[np.bool_]: ...


ndimage = cast(Scipy, importlib.import_module("scipy.ndimage"))

SHAPES = [(41,), (23, 29), (11, 13, 15)]
CASES = [(shape, c) for shape in SHAPES for c in range(1, len(shape) + 1)]


def random_mask(shape: tuple[int, ...], density: float, seed: int) -> NDArray[np.bool_]:
    return np.random.default_rng(seed).random(shape) < density


def test_generate_binary_structure_matches_scipy() -> None:
    for rank in range(1, 5):
        for connectivity in range(1, rank + 1):
            np.testing.assert_array_equal(
                generate_binary_structure(rank, connectivity),
                ndimage.generate_binary_structure(rank, connectivity),
            )


@pytest.mark.parametrize("border_value", [0, 1])
@pytest.mark.parametrize("iterations", [1, 2, 3, 0, -1])
@pytest.mark.parametrize("masked", [False, True])
@pytest.mark.parametrize(("shape", "connectivity"), CASES)
@pytest.mark.parametrize(
    ("ours", "theirs"),
    [
        (binary_erosion, ndimage.binary_erosion),
        (binary_dilation, ndimage.binary_dilation),
    ],
)
def test_erosion_and_dilation_match_scipy(
    ours: Morphology,
    theirs: Morphology,
    shape: tuple[int, ...],
    connectivity: int,
    masked: bool,
    iterations: int,
    border_value: int,
) -> None:
    structure = ndimage.generate_binary_structure(len(shape), connectivity)
    for density in (0.1, 0.5, 0.9):
        seed = int(density * 10) + 7 * connectivity
        data = random_mask(shape, density, seed)
        mask = random_mask(shape, 0.8, seed + 1) if masked else None
        expected = theirs(data, structure, iterations, mask, None, border_value)
        result = ours(data, structure, iterations, mask, None, border_value)
        assert result.dtype == np.bool_
        np.testing.assert_array_equal(result, expected)


@pytest.mark.parametrize("iterations", [1, 2, 0])
@pytest.mark.parametrize("masked", [False, True])
@pytest.mark.parametrize(("shape", "connectivity"), CASES)
def test_opening_matches_scipy(
    shape: tuple[int, ...], connectivity: int, masked: bool, iterations: int
) -> None:
    structure = ndimage.generate_binary_structure(len(shape), connectivity)
    for border_value in (0, 1):
        data = random_mask(shape, 0.7, seed=connectivity)
        mask = random_mask(shape, 0.85, seed=11) if masked else None
        np.testing.assert_array_equal(
            binary_opening(data, structure, iterations, None, 0, mask, border_value),
            ndimage.binary_opening(data, structure, iterations, None, 0, mask, border_value),
        )


def test_opening_default_call_site() -> None:
    data = random_mask((60, 70), 0.75, seed=4)
    np.testing.assert_array_equal(
        binary_opening(data, iterations=2), ndimage.binary_opening(data, iterations=2)
    )


@pytest.mark.parametrize("border_value", [0, 1])
@pytest.mark.parametrize("masked", [False, True])
@pytest.mark.parametrize(("shape", "connectivity"), CASES)
def test_propagation_matches_scipy(
    shape: tuple[int, ...], connectivity: int, masked: bool, border_value: int
) -> None:
    structure = ndimage.generate_binary_structure(len(shape), connectivity)
    for density in (0.3, 0.6, 0.8):
        # Seeds fall both inside and outside the mask.
        seeds = random_mask(shape, 0.02, seed=int(density * 10))
        mask = random_mask(shape, density, seed=1) if masked else None
        expected = ndimage.binary_propagation(seeds, structure, mask, None, border_value)
        result = binary_propagation(seeds, structure, mask, None, border_value)
        np.testing.assert_array_equal(result, expected)


def test_propagation_from_edge_seeds() -> None:
    mask = random_mask((120, 130), 0.62, seed=8)
    seeds = np.zeros_like(mask)
    seeds[0, :] = seeds[-1, :] = seeds[:, 0] = seeds[:, -1] = True
    np.testing.assert_array_equal(
        binary_propagation(seeds, mask=mask), ndimage.binary_propagation(seeds, mask=mask)
    )


@pytest.mark.parametrize(("shape", "connectivity"), CASES)
def test_fill_holes_matches_scipy(shape: tuple[int, ...], connectivity: int) -> None:
    structure = ndimage.generate_binary_structure(len(shape), connectivity)
    for density in (0.3, 0.55, 0.7, 0.9):
        data = random_mask(shape, density, seed=int(density * 100))
        np.testing.assert_array_equal(
            binary_fill_holes(data, structure), ndimage.binary_fill_holes(data, structure)
        )


def test_fill_holes_nested_shells_and_border() -> None:
    data = np.zeros((31, 33, 35), dtype=np.uint8)
    for k, width in enumerate((12, 8, 4)):
        lo, hi = 3 + 2 * k, 3 + 2 * k + width
        data[lo:hi, lo:hi, lo:hi] = 1 if k % 2 == 0 else 0
    data[0, 0, 0] = 1
    data[:, 15, 0] = 1
    np.testing.assert_array_equal(binary_fill_holes(data), ndimage.binary_fill_holes(data))
    radius = np.linalg.norm(np.indices(data.shape) - 16, axis=0)
    shell = (radius < 12) & (radius > 6)
    np.testing.assert_array_equal(binary_fill_holes(shell), ndimage.binary_fill_holes(shell))


@pytest.mark.parametrize("shape", [(25,), (12, 14), (6, 7, 8)])
@pytest.mark.parametrize("border_value", [0, 1])
@pytest.mark.parametrize(
    ("ours", "theirs"),
    [
        (binary_erosion, ndimage.binary_erosion),
        (binary_dilation, ndimage.binary_dilation),
        (binary_opening, ndimage.binary_opening),
    ],
)
def test_degenerate_inputs(
    ours: Morphology, theirs: Morphology, shape: tuple[int, ...], border_value: int
) -> None:
    single = np.zeros(shape, dtype=bool)
    single[tuple(s // 2 for s in shape)] = True
    for data in (np.zeros(shape, bool), np.ones(shape, bool), single):
        np.testing.assert_array_equal(
            ours(data, border_value=border_value), theirs(data, border_value=border_value)
        )
        np.testing.assert_array_equal(
            binary_propagation(data, border_value=border_value),
            ndimage.binary_propagation(data, border_value=border_value),
        )
        np.testing.assert_array_equal(binary_fill_holes(data), ndimage.binary_fill_holes(data))


def test_input_dtypes_layouts_and_mask_types() -> None:
    values = np.random.default_rng(2).integers(-1, 2, size=(14, 16, 18))
    mask = np.random.default_rng(3).integers(0, 3, size=values.shape)
    for array in (
        values,
        values.astype(np.float64),
        values.astype(np.uint8),
        np.asfortranarray(values),
        values[::2, ::-1],
    ):
        m = mask[tuple(slice(0, s) for s in array.shape)]
        for border_value in (0, 1):
            np.testing.assert_array_equal(
                binary_erosion(array, None, 2, m, None, border_value),
                ndimage.binary_erosion(array, None, 2, m, None, border_value),
            )
            np.testing.assert_array_equal(
                binary_dilation(array, None, -1, m, None, border_value),
                ndimage.binary_dilation(array, None, -1, m, None, border_value),
            )
        np.testing.assert_array_equal(binary_fill_holes(array), ndimage.binary_fill_holes(array))


def test_full_ones_structure_is_corner_connectivity() -> None:
    data = random_mask((12, 12, 12), 0.7, seed=9)
    ones = np.ones((3, 3, 3))
    np.testing.assert_array_equal(binary_erosion(data, ones), ndimage.binary_erosion(data, ones))


def test_unsupported_structure_raises() -> None:
    with pytest.raises(InvalidInputError):
        binary_erosion(np.ones((5, 5), bool), np.eye(3))


@pytest.mark.parametrize("brute_force", [False, True])
@pytest.mark.parametrize("iterations", [2, 0])
@pytest.mark.parametrize(
    "values",
    [np.array([0.0, 0.5, 1.0, np.nan]), np.array([0, 256, 1, 512], dtype=np.int16)],
)
def test_masks_changed_by_int8_cast_match_scipy(
    values: NDArray[np.generic], iterations: int, brute_force: bool
) -> None:
    # Without brute_force, SciPy tests mask.astype(np.int8) after the first pass, where
    # 0.5, NaN, 256 and 512 no longer count as inside.
    rng = np.random.default_rng(11)
    image = rng.random((23, 29)) < 0.5
    mask = rng.choice(values, size=image.shape)
    pairs: list[tuple[Morphology, Morphology]] = [
        (binary_erosion, ndimage.binary_erosion),
        (binary_dilation, ndimage.binary_dilation),
        (binary_opening, ndimage.binary_opening),
    ]
    with np.errstate(invalid="ignore"):
        for ours, theirs in pairs:
            np.testing.assert_array_equal(
                ours(image, iterations=iterations, mask=mask, brute_force=brute_force),
                theirs(image, iterations=iterations, mask=mask, brute_force=brute_force),
            )
        seeds = rng.random(image.shape) < 0.05
        np.testing.assert_array_equal(
            binary_propagation(seeds, mask=mask), ndimage.binary_propagation(seeds, mask=mask)
        )
