"""``rustradiomics.ndimage.distance_transform_edt`` against ``scipy.ndimage``, bit for bit.

SciPy picks among equidistant zero elements with floating-point comparisons, so lattices of
zeros under spacings that do not round exactly test its tie-breaking, not only the
distances.
"""

from __future__ import annotations

import importlib
from collections.abc import Callable, Sequence
from typing import Protocol, cast

import numpy as np
import pytest
from numpy.typing import ArrayLike, NDArray
from rustradiomics.ndimage import _distance as rust

type Distances = NDArray[np.float64]
type Indices = NDArray[np.int32]
type Result = Distances | Indices | tuple[Distances, Indices] | None


class Distance(Protocol):
    """``scipy.ndimage.distance_transform_edt``, which SciPy ships without stubs."""

    def distance_transform_edt(
        self,
        input: ArrayLike,
        sampling: float | Sequence[float] | None = None,
        return_distances: bool = True,
        return_indices: bool = False,
        distances: Distances | None = None,
        indices: Indices | None = None,
    ) -> Result: ...


scipy = cast(Distance, importlib.import_module("scipy.ndimage"))

type Case = Callable[[np.random.Generator, tuple[int, ...]], NDArray[np.bool_]]

SHAPES = {1: (61,), 2: (37, 53), 3: (19, 23, 17)}


def lattice(step: int, offset: int) -> Case:
    """Zeros on a lattice: most elements have several equidistant nearest zeros."""

    def make(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
        grid = np.ones(shape, dtype=bool)
        grid[tuple(slice(offset, None, step) for _ in shape)] = False
        return grid

    return make


def random(density: float) -> Case:
    def make(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
        return rng.random(shape) < density

    return make


def single_zero(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
    grid = np.ones(shape, dtype=bool)
    grid[tuple(int(rng.integers(n)) for n in shape)] = False
    return grid


def zero_plane(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
    """A one-element-thick layer of zeros across the last axis."""
    grid = np.ones(shape, dtype=bool)
    grid[..., shape[-1] // 3] = False
    return grid


def thin_foreground(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
    """Diagonal one-element-thick foreground lines in a zero background."""
    grid = np.zeros(shape, dtype=bool)
    coordinates = np.indices(shape).sum(axis=0)
    grid[coordinates % 7 == 0] = True
    return grid


def all_foreground(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
    return np.ones(shape, dtype=bool)


def all_background(rng: np.random.Generator, shape: tuple[int, ...]) -> NDArray[np.bool_]:
    return np.zeros(shape, dtype=bool)


CASES: dict[str, Case] = {
    "random-half": random(0.5),
    "random-sparse-zeros": random(0.97),
    "lattice-2": lattice(2, 0),
    "lattice-3": lattice(3, 1),
    "lattice-4": lattice(4, 2),
    "single-zero": single_zero,
    "zero-plane": zero_plane,
    "thin-foreground": thin_foreground,
    "all-foreground": all_foreground,
    "all-background": all_background,
}

# Unit, isotropic and anisotropic spacings; 0.1, 0.3 and 0.7 make products that round.
SAMPLINGS: dict[str, Callable[[int], float | tuple[float, ...] | None]] = {
    "none": lambda ndim: None,
    "isotropic": lambda ndim: 0.7,
    "anisotropic": lambda ndim: (2.5, 0.8, 0.8)[-ndim:],
    "rounding": lambda ndim: (0.3, 0.1, 0.7)[-ndim:],
    "wide": lambda ndim: (1.25, 0.5, 3.0)[:ndim],
}


def assert_matches(input: NDArray[np.generic], sampling: float | Sequence[float] | None) -> None:
    expected = scipy.distance_transform_edt(input, sampling, return_indices=True)
    actual = rust.distance_transform_edt(input, sampling, return_indices=True)
    assert isinstance(expected, tuple)
    for result, reference in zip(actual, expected, strict=True):
        assert result.dtype == reference.dtype
        assert result.shape == reference.shape
        np.testing.assert_array_equal(result, reference)


@pytest.mark.parametrize("sampling", SAMPLINGS)
@pytest.mark.parametrize("case", CASES)
@pytest.mark.parametrize("ndim", [1, 2, 3])
def test_matches_scipy(ndim: int, case: str, sampling: str) -> None:
    rng = np.random.default_rng([ndim, len(case), len(sampling)])
    assert_matches(CASES[case](rng, SHAPES[ndim]), SAMPLINGS[sampling](ndim))


def test_random_spacings_and_shapes_match_scipy() -> None:
    rng = np.random.default_rng(7)
    for _ in range(60):
        ndim = int(rng.integers(1, 5))
        shape = tuple(int(n) for n in rng.integers(1, 13 if ndim == 4 else 24, ndim))
        input = rng.random(shape) < rng.uniform(0.3, 0.99)
        sampling = tuple(float(s) for s in rng.uniform(0.05, 4.0, ndim))
        assert_matches(input, sampling)


@pytest.mark.parametrize(
    "first", [-0.7, 0.0, 1e-170, 1e160], ids=["negative", "zero", "underflow", "overflow"]
)
def test_degenerate_spacings_match_scipy(first: float) -> None:
    # Spacings whose squares are not normal, or that are not positive, leave SciPy's
    # envelope comparisons unlike integer distances; they take the general envelope.
    rng = np.random.default_rng(13)
    for shape in [(31, 26), (12, 9, 14)]:
        sampling = (first, *[0.9] * (len(shape) - 1))
        # SciPy's NumPy distance computation overflows to inf for the largest spacing.
        with np.errstate(over="ignore"):
            assert_matches(rng.random(shape) < 0.8, sampling)
            assert_matches(lattice(3, 1)(rng, shape), sampling)


def test_largest_parity_volume_matches_scipy() -> None:
    rng = np.random.default_rng(64)
    input = rng.random((64, 64, 64)) < 0.995
    assert_matches(input, (2.5, 0.8, 0.8))


@pytest.mark.parametrize(
    "dtype", [np.bool_, np.uint8, np.int8, np.int16, np.uint32, np.int64, np.float32, np.float64]
)
def test_input_dtypes_treat_nonzero_as_foreground(dtype: type[np.generic]) -> None:
    rng = np.random.default_rng(3)
    values = rng.integers(-3, 4, (29, 31)).astype(dtype)
    if np.issubdtype(dtype, np.floating):
        # -0.0 is background and NaN is foreground, as for NumPy truthiness.
        values[0, :5] = -0.0
        values[5, 5:9] = np.nan
    assert_matches(values, (0.5, 1.25))


def test_call_site_padded_masks_and_complements_match_scipy() -> None:
    rng = np.random.default_rng(11)
    yy, xx = np.mgrid[:48, :40]
    for spacing in [(0.7, 0.7), (0.5, 1.25), (0.976562, 0.976562), (3.0, 0.68359375)]:
        for _ in range(3):
            cy, cx, ry, rx = rng.uniform([14, 12, 5, 4], [34, 28, 13, 11])
            inside = ((yy - cy) / ry) ** 2 + ((xx - cx) / rx) ** 2 < 1.0
            padded = np.pad(inside & (rng.random((48, 40)) < 0.98), 1)
            assert_matches(padded, spacing)
            assert_matches(~padded, spacing)


def test_return_options_and_output_arrays_match_scipy() -> None:
    rng = np.random.default_rng(5)
    input = rng.random((17, 22)) < 0.9
    sampling = (0.3, 0.7)
    distances_only = rust.distance_transform_edt(input, sampling)
    indices_only = rust.distance_transform_edt(input, sampling, False, True)
    expected = scipy.distance_transform_edt(input, sampling, return_indices=True)
    assert isinstance(expected, tuple)
    np.testing.assert_array_equal(distances_only, expected[0])
    assert isinstance(indices_only, np.ndarray)
    np.testing.assert_array_equal(indices_only, expected[1])

    distances = np.full(input.shape, -1.0)
    indices = np.full((2, *input.shape), -7, dtype=np.int32)
    result = rust.distance_transform_edt(
        input, sampling, return_indices=True, distances=distances, indices=indices
    )
    assert result is None
    np.testing.assert_array_equal(distances, expected[0])
    np.testing.assert_array_equal(indices, expected[1])


def test_output_indices_without_zeros_keep_scipy_leftovers() -> None:
    # SciPy writes only the first plane of `indices` when there is no zero element and
    # measures distances to the values left in the other planes.
    input = np.ones((4, 5, 3), dtype=np.uint8)
    # astype: on Windows `% 5` returns np.intc, which SciPy rejects as not np.int32.
    leftovers = (np.arange(3 * 4 * 5 * 3).reshape(3, 4, 5, 3) % 5).astype(np.int32)
    expected_indices = leftovers.copy()
    actual_indices = leftovers.copy()
    expected = scipy.distance_transform_edt(
        input, (0.3, 1.0, 2.0), return_indices=True, indices=expected_indices
    )
    actual = rust.distance_transform_edt(
        input, (0.3, 1.0, 2.0), return_indices=True, indices=actual_indices
    )
    assert isinstance(expected, np.ndarray)
    assert isinstance(actual, np.ndarray)
    np.testing.assert_array_equal(actual, expected)
    np.testing.assert_array_equal(actual_indices, expected_indices)


def test_zero_dimensional_and_empty_inputs_match_scipy() -> None:
    for input in [np.array(5.0), np.array(0), np.zeros((0, 4), dtype=bool)]:
        assert_matches(input, None)
