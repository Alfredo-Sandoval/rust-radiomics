"""``rustradiomics.ndimage.gaussian_filter1d`` against ``scipy.ndimage``, bit for bit.

SciPy's macOS arm64 build fuses multiply-adds for kernels of fewer than ten pairs of taps and
rounds the products of the leading groups of eight pairs separately for longer kernels,
so the radii below cover both sides of that boundary.
"""

from __future__ import annotations

import importlib
import platform
import sys
from typing import Protocol, cast

import numpy as np
import pytest
from numpy.typing import ArrayLike, DTypeLike, NDArray
from rustradiomics import _native
from rustradiomics.errors import InvalidInputError
from rustradiomics.ndimage import _filters as rust


class Filters(Protocol):
    """The filters of ``scipy.ndimage``, which SciPy ships without stubs."""

    def gaussian_filter1d(
        self,
        input: ArrayLike,
        sigma: float,
        axis: int = -1,
        order: int = 0,
        output: NDArray[np.generic] | DTypeLike | None = None,
        mode: str = "reflect",
        cval: float = 0.0,
        truncate: float = 4.0,
        *,
        radius: int | None = None,
    ) -> NDArray[np.generic]: ...
    def correlate1d(
        self,
        input: ArrayLike,
        weights: ArrayLike,
        axis: int = -1,
        output: NDArray[np.generic] | DTypeLike | None = None,
        mode: str = "reflect",
        cval: float = 0.0,
        origin: int = 0,
    ) -> NDArray[np.generic]: ...


scipy = cast(Filters, importlib.import_module("scipy.ndimage"))

MODES = [
    "reflect",
    "grid-mirror",
    "constant",
    "grid-constant",
    "nearest",
    "mirror",
    "wrap",
    "grid-wrap",
]

# Radii 1, 8 and 9 fuse every pair; 10, 17 and 24 round leading groups of eight. Sigma 9
# reaches 36 samples past lines as short as 5, so extensions wrap around repeatedly.
SIGMAS = [0.3, 2.0, 2.3, 2.5, 4.2, 6.0, 9.0]

SHAPES = [(97,), (5, 31), (23, 6, 11)]


def assert_same(actual: NDArray[np.generic], expected: NDArray[np.generic]) -> None:
    assert actual.dtype == expected.dtype
    assert actual.shape == expected.shape
    np.testing.assert_array_equal(actual, expected)


@pytest.mark.parametrize("sigma", SIGMAS)
@pytest.mark.parametrize("mode", MODES)
def test_float_inputs_match_scipy_on_every_axis(mode: str, sigma: float) -> None:
    rng = np.random.default_rng([MODES.index(mode), SIGMAS.index(sigma)])
    for shape in SHAPES:
        for dtype in [np.float32, np.float64]:
            input = (rng.standard_normal(shape) * 100.0).astype(dtype)
            for axis in range(-len(shape), len(shape)):
                expected = scipy.gaussian_filter1d(input, sigma, axis, mode=mode, cval=1.5)
                actual = rust.gaussian_filter1d(input, sigma, axis, mode=mode, cval=1.5)
                assert_same(actual, expected)


def test_radius_and_truncate_match_scipy() -> None:
    rng = np.random.default_rng(2)
    input = rng.standard_normal((9, 40))
    for sigma, truncate, radius in [
        (1.7, 4.0, 0),
        (1.7, 4.0, 12),
        (3.1, 2.0, None),
        (0.8, 9.5, None),
    ]:
        expected = scipy.gaussian_filter1d(input, sigma, truncate=truncate, radius=radius)
        actual = rust.gaussian_filter1d(input, sigma, truncate=truncate, radius=radius)
        assert_same(actual, expected)


def test_call_site_importance_map_lines_match_scipy() -> None:
    # nnU-Net's Gaussian importance map filters a centered impulse with sigma = size / 8.
    for size in [64, 128, 160, 192]:
        for dtype in [np.float32, np.float64]:
            impulse = np.zeros(size, dtype=dtype)
            impulse[size // 2] = 1
            expected = scipy.gaussian_filter1d(impulse, size / 8, 0, mode="constant", cval=0)
            actual = rust.gaussian_filter1d(impulse, size / 8, 0, mode="constant", cval=0)
            assert_same(actual, expected)


@pytest.mark.parametrize(
    "dtype",
    [np.uint8, np.int8, np.uint16, np.int16, np.uint32, np.int32, np.uint64, np.int64],
)
def test_integer_inputs_round_into_their_dtype_like_scipy(dtype: type[np.integer]) -> None:
    info = np.iinfo(dtype)
    rng = np.random.default_rng(int(info.bits))
    low, high = max(int(info.min), -(2**40)), min(int(info.max), 2**40)
    input = rng.integers(low, high, (12, 30), endpoint=True, dtype=dtype)
    for mode in ["reflect", "constant", "wrap"]:
        for axis in [0, 1]:
            expected = scipy.gaussian_filter1d(input, 1.3, axis, mode=mode, cval=low)
            actual = rust.gaussian_filter1d(input, 1.3, axis, mode=mode, cval=low)
            assert_same(actual, expected)


def test_output_dtypes_and_arrays_match_scipy() -> None:
    rng = np.random.default_rng(4)
    input = rng.standard_normal((14, 25)).astype(np.float32)
    flags = rng.random((14, 25)) < 0.5
    for source, output in [(input, np.float64), (input, "float32"), (flags, np.float32)]:
        expected = scipy.gaussian_filter1d(source, 2.2, 0, output=output, mode="nearest")
        actual = rust.gaussian_filter1d(source, 2.2, 0, output=output, mode="nearest")
        assert_same(actual, expected)
    expected_array = np.zeros((14, 25))
    actual_array = np.zeros((14, 25))
    expected = scipy.gaussian_filter1d(input, 3.0, output=expected_array, mode="mirror")
    actual = rust.gaussian_filter1d(input, 3.0, output=actual_array, mode="mirror")
    assert actual is actual_array
    assert_same(actual_array, expected_array)
    # Filtering in place: the output array is the input.
    expected_inplace = input.copy()
    actual_inplace = input.copy()
    scipy.gaussian_filter1d(expected_inplace, 3.0, 0, output=expected_inplace)
    rust.gaussian_filter1d(actual_inplace, 3.0, 0, output=actual_inplace)
    assert_same(actual_inplace, expected_inplace)


LEFT = -np.linspace(1.0, 2.1, 12)


@pytest.mark.parametrize(
    "kernel",
    [
        np.array([0.2, -0.7, 1.1, 0.4]),
        np.array([0.3, 0.1, 0.5, -0.2, 0.9]),
        np.sin(np.arange(1.0, 24.0)),
        np.array([-1.0, 0.0, 1.0]),
        np.concatenate([LEFT, [0.0], -LEFT[::-1]]),
        # Symmetric to within DBL_EPSILON, so SciPy reads only the left half.
        np.array([0.25, 0.5, 0.25 + 1e-16]),
    ],
    ids=["even-length", "general", "general-long", "odd", "odd-long", "near-symmetric"],
)
def test_native_correlation_kernels_match_scipy(kernel: NDArray[np.float64]) -> None:
    # Gaussian weights are symmetric; these reach the general and antisymmetric paths of
    # the native correlation that `gaussian_filter1d` uses.
    rng = np.random.default_rng(len(kernel))
    input = rng.standard_normal((7, 33))
    for mode in ["reflect", "constant", "wrap"]:
        for axis in [0, 1]:
            expected = scipy.correlate1d(input, kernel, axis, mode=mode, cval=0.5)
            actual = _native.ndimage_correlate1d(input, kernel, axis, mode, 0.5, input.dtype)
            assert_same(actual, expected)


@pytest.mark.skipif(
    (sys.platform, platform.machine()) != ("darwin", "arm64"),
    reason="SciPy converts out-of-range doubles with a C cast whose result depends on the "
    "compiler: GCC on Linux aarch64 saturates negative values stored to unsigned types at 0",
)
def test_out_of_range_integer_outputs_wrap_like_scipy_on_macos_arm64() -> None:
    input = np.linspace(-70000.0, 70000.0, 41)
    for dtype in [np.uint8, np.int8, np.uint16, np.int16, np.uint32, np.int32]:
        expected = scipy.gaussian_filter1d(input, 0.6, output=dtype, mode="nearest")
        actual = rust.gaussian_filter1d(input, 0.6, output=dtype, mode="nearest")
        assert_same(actual, expected)


def test_output_overlapping_input_raises() -> None:
    # SciPy writes back in batches of lines, so a reversed view of the input as output
    # reads rows it has already overwritten; the native result cannot reproduce that.
    image = np.random.default_rng(5).standard_normal((40, 30))
    with pytest.raises(InvalidInputError):
        rust.gaussian_filter1d(image, 2.0, axis=1, output=image[::-1])
