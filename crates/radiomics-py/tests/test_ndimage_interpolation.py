"""``rustradiomics.ndimage`` interpolation against ``scipy.ndimage``, compared bit for bit.

NaN inputs and NaN ``cval`` are compared only for float outputs: SciPy converts NaN to an
integer with a C cast that is undefined behavior, so its integer result is platform
dependent.
"""

from __future__ import annotations

import importlib
from collections.abc import Callable, Sequence
from typing import Protocol, cast

import numpy as np
import pytest
from numpy.typing import ArrayLike, DTypeLike, NDArray
from rustradiomics.errors import InvalidInputError
from rustradiomics.ndimage import _interpolation as rust


class Interpolation(Protocol):
    """The interpolation functions of ``scipy.ndimage``, which SciPy ships without stubs."""

    def map_coordinates(
        self,
        input: ArrayLike,
        coordinates: ArrayLike,
        output: DTypeLike | None = None,
        order: int = 3,
        mode: str = "constant",
        cval: float = 0.0,
        prefilter: bool = True,
    ) -> NDArray[np.generic]: ...
    def affine_transform(
        self,
        input: ArrayLike,
        matrix: ArrayLike,
        offset: ArrayLike = 0.0,
        output_shape: Sequence[int] | None = None,
        output: DTypeLike | None = None,
        order: int = 3,
        mode: str = "constant",
        cval: float = 0.0,
        prefilter: bool = True,
    ) -> NDArray[np.generic]: ...


scipy = cast(Interpolation, importlib.import_module("scipy.ndimage"))

type Run = Callable[
    [Interpolation, NDArray[np.generic], DTypeLike | None, float], NDArray[np.generic]
]

INPUT_DTYPES = [
    np.bool_,
    np.uint8,
    np.int8,
    np.uint16,
    np.int16,
    np.uint32,
    np.int32,
    np.uint64,
    np.int64,
    np.float32,
    np.float64,
]
OUTPUT_DTYPES: list[DTypeLike | None] = [
    None,
    np.float32,
    np.float64,
    np.int8,
    np.uint8,
    np.int16,
    np.uint16,
    np.int32,
    np.uint32,
    np.int64,
    np.uint64,
]
# 300.5 saturates 8-bit outputs and rounds half away from zero; -3.7 clamps unsigned ones.
CVALS = [0.0, -3.7, 300.5]
MODES = ["constant", "nearest"]


def _values(
    shape: tuple[int, ...], dtype: DTypeLike, rng: np.random.Generator, *, specials: bool
) -> NDArray[np.generic]:
    kind = np.dtype(dtype)
    if kind == np.bool_:
        return rng.random(shape) < 0.5
    if kind.kind in "iu":
        info = np.iinfo(kind.str)
        # Bounded so 64-bit outputs never saturate, where SciPy's cast is undefined.
        low, high = max(int(info.min), -(2**40)), min(int(info.max), 2**40)
        return rng.integers(low, high, size=shape, endpoint=True).astype(kind)
    values = rng.normal(0.0, 1000.0, size=shape).astype(kind)
    if specials:
        flat = values.reshape(-1)
        hits = rng.choice(flat.size, size=max(1, flat.size // 40), replace=False)
        flat[hits] = rng.choice(np.array([np.nan, np.inf, -np.inf, -0.0]), size=hits.size)
    return values


def _coordinates(
    shape: tuple[int, ...], points: tuple[int, ...], rng: np.random.Generator, *, nan: bool
) -> NDArray[np.float64]:
    """Coordinates inside, on the boundary, just and far outside, and at half-integers."""
    count = int(np.prod(points))
    axes: list[NDArray[np.float64]] = []
    for n in shape:
        last = float(n - 1)
        special = [0.0, last, -1e-9, 1e-9, last - 1e-9, last + 1e-9, -0.5, last + 0.5]
        special += [-0.5 - 1e-9, -0.5 + 1e-9, -1.0, float(n), -100.0, n + 100.0, -1e6, 1e6]
        if nan:
            special.append(np.nan)
        pool = np.concatenate([special, np.arange(n) + 0.5, np.arange(n, dtype=np.float64)])
        picks = rng.choice(pool, size=count)
        uniform = rng.uniform(-1.5, n + 0.5, size=count)
        axes.append(np.where(rng.random(count) < 0.5, picks, uniform))
    return np.stack(axes).reshape((len(shape), *points))


def _assert_identical(actual: NDArray[np.generic], expected: NDArray[np.generic]) -> None:
    assert actual.dtype == expected.dtype
    assert actual.shape == expected.shape
    if actual.dtype.kind == "f":
        bits = np.dtype(f"u{actual.dtype.itemsize}")
        np.testing.assert_array_equal(actual.view(bits), expected.view(bits))
    else:
        np.testing.assert_array_equal(actual, expected)


def _compare_outputs(
    dtype: DTypeLike, shape: tuple[int, ...], rng: np.random.Generator, run: Run
) -> None:
    """Compare every output dtype and cval, with NaN and other specials for float outputs."""
    clean = _values(shape, dtype, rng, specials=False)
    special = _values(shape, dtype, rng, specials=np.dtype(dtype).kind == "f")
    for output in OUTPUT_DTYPES:
        if output is None and dtype == np.bool_:
            continue
        floating = np.dtype(dtype if output is None else output).kind == "f"
        image = special if floating else clean
        for cval in [*CVALS, np.nan] if floating else CVALS:
            _assert_identical(run(rust, image, output, cval), run(scipy, image, output, cval))


@pytest.mark.parametrize("dtype", INPUT_DTYPES)
@pytest.mark.parametrize("shape", [(13,), (1,), (2,), (9, 11), (1, 5), (5, 6, 7), (2, 1, 4)])
@pytest.mark.parametrize("order", [0, 1, 3])
@pytest.mark.parametrize("mode", MODES)
def test_map_coordinates_matches_scipy(
    dtype: DTypeLike, shape: tuple[int, ...], order: int, mode: str
) -> None:
    rng = np.random.default_rng([order, len(shape), *shape])
    # Coordinates of shape (ndim, N) for 2-d inputs and (ndim, H, W) otherwise.
    points = (400,) if len(shape) == 2 else (16, 25)
    coordinates = _coordinates(shape, points, rng, nan=mode == "constant")

    def run(
        nd: Interpolation, image: NDArray[np.generic], output: DTypeLike | None, cval: float
    ) -> NDArray[np.generic]:
        return nd.map_coordinates(image, coordinates, output, order=order, mode=mode, cval=cval)

    _compare_outputs(dtype, shape, rng, run)


def _rotation(ndim: int, rng: np.random.Generator) -> NDArray[np.float64]:
    q, r = np.linalg.qr(rng.normal(size=(ndim, ndim)))
    return q * np.sign(np.diag(r))


def _affine_case(
    form: str, shape: tuple[int, ...], output_shape: tuple[int, ...], rng: np.random.Generator
) -> tuple[NDArray[np.float64], float | NDArray[np.float64], tuple[int, ...]]:
    """A matrix in one of SciPy's accepted forms, its offset and the output shape."""
    ndim = len(shape)
    linear = _rotation(ndim, rng) @ np.diag(rng.uniform(0.6, 1.4, ndim))
    center_in = (np.array(shape) - 1) / 2
    center_out = (np.array(output_shape) - 1) / 2
    offset = center_in - linear @ center_out + rng.uniform(-1.0, 1.0, ndim)
    if form == "general":
        return linear, offset, output_shape
    if form == "diagonal":
        return rng.uniform(-1.6, 1.6, ndim), 0.75, output_shape
    if form == "homogeneous":
        square = np.eye(ndim + 1)
        square[:ndim, :ndim] = linear
        square[:ndim, ndim] = offset
        return square, 5.0, output_shape
    if form == "augmented":
        return np.column_stack([linear, offset]), 5.0, output_shape
    if form == "grid":
        # Coordinates land exactly on samples and half-samples, including both edges.
        return 0.5 * np.eye(ndim), -1.0, output_shape
    assert form == "rank-changing"
    return linear[:, :-1], offset, output_shape[:-1]


FORMS = ["general", "diagonal", "homogeneous", "augmented", "grid", "rank-changing"]
AFFINE_SHAPES = [((12,), (15,)), ((7, 9), (8, 11)), ((5, 6, 7), (6, 8, 5))]
AFFINE_CASES = [
    (shape, output_shape, form)
    for shape, output_shape in AFFINE_SHAPES
    for form in FORMS
    if not (form == "rank-changing" and len(shape) == 1)
]


@pytest.mark.parametrize("dtype", [np.uint8, np.int16, np.uint16, np.int32, np.float32, np.float64])
@pytest.mark.parametrize(("shape", "output_shape", "form"), AFFINE_CASES)
@pytest.mark.parametrize("order", [0, 1, 3])
@pytest.mark.parametrize("mode", MODES)
def test_affine_transform_matches_scipy(
    dtype: DTypeLike,
    shape: tuple[int, ...],
    output_shape: tuple[int, ...],
    form: str,
    order: int,
    mode: str,
) -> None:
    rng = np.random.default_rng([order, len(shape), FORMS.index(form)])
    matrix, offset, out_shape = _affine_case(form, shape, output_shape, rng)

    def run(
        nd: Interpolation, image: NDArray[np.generic], output: DTypeLike | None, cval: float
    ) -> NDArray[np.generic]:
        return nd.affine_transform(
            image, matrix, offset, out_shape, output, order=order, mode=mode, cval=cval
        )

    _compare_outputs(dtype, shape, rng, run)


def _oblique_plane(shape: tuple[int, ...], rows: int, columns: int) -> NDArray[np.float64]:
    """A tilted plane through the volume center that also leaves the volume."""
    center = (np.array(shape) - 1) / 2
    u = np.array([0.1, 0.35, 0.93])
    v = np.cross(u, [0.6, -0.7, 0.2])
    u, v = u / np.linalg.norm(u), v / np.linalg.norm(v)
    i, j = np.meshgrid(np.arange(rows) - rows / 2, np.arange(columns) - columns / 2, indexing="ij")
    return center[:, None, None] + 1.1 * (u[:, None, None] * i + v[:, None, None] * j)


def _call_sites() -> dict[str, Callable[[Interpolation], NDArray[np.generic]]]:
    """The calls Radium and RadNN make, on small volumes."""
    rng = np.random.default_rng(7)
    shape = (40, 48, 36)
    ct = rng.integers(-1024, 3000, size=shape).astype(np.int16)
    dose = rng.gamma(2.0, 10.0, size=shape).astype(np.float32)
    labels = rng.integers(0, 6, size=shape).astype(np.uint8)
    plane = _oblique_plane(shape, 56, 60)
    axes = [np.linspace(0, n - 1, m) for n, m in zip(shape, (29, 61, 50), strict=True)]
    grid = np.array(np.meshgrid(*axes, indexing="ij"))
    matrix = _rotation(3, rng) @ np.diag([0.8, 0.55, 1.2])
    offset = rng.uniform(-3.0, 3.0, 3)
    new_grid = (44, 50, 30)
    return {
        "fusion": lambda nd: nd.map_coordinates(
            ct, plane, order=1, mode="nearest", output=np.float32
        ),
        "dose": lambda nd: nd.map_coordinates(
            dose, plane, order=1, mode="nearest", output=np.float32
        ),
        "oblique": lambda nd: nd.map_coordinates(
            ct, plane, order=1, mode="constant", cval=np.nan, output=np.float64
        ),
        "labels": lambda nd: nd.map_coordinates(labels, plane, order=0, mode="constant", cval=0),
        "nnunet-seg": lambda nd: nd.map_coordinates(labels, grid, order=0, mode="nearest"),
        "nnunet-data": lambda nd: nd.map_coordinates(dose, grid, order=1, mode="nearest"),
        "resample-order0": lambda nd: nd.affine_transform(
            ct, matrix, offset, new_grid, order=0, cval=-1024
        ),
        "resample-order1": lambda nd: nd.affine_transform(
            ct, matrix, offset, new_grid, output=ct.dtype, order=1, cval=-1024
        ),
        "resample-float32": lambda nd: nd.affine_transform(
            ct, matrix, offset, new_grid, output=np.float32, order=1, cval=-1024.0
        ),
    }


@pytest.mark.parametrize("case", list(_call_sites()))
def test_radium_call_sites_match_scipy(case: str) -> None:
    call = _call_sites()[case]
    _assert_identical(call(rust), call(scipy))


def test_unsupported_arguments_raise_instead_of_approximating() -> None:
    image = np.zeros((4, 5))
    coordinates = np.zeros((2, 3))
    for fn, arg in ((rust.map_coordinates, coordinates), (rust.affine_transform, np.eye(2))):
        for order in (-1, 2, 4, 5):
            with pytest.raises(InvalidInputError, match="order"):
                fn(image, arg, order=order)
    with pytest.raises(InvalidInputError, match="mode"):
        rust.map_coordinates(image, coordinates, order=1, mode="reflect")
    with pytest.raises(InvalidInputError, match="output arrays"):
        rust.affine_transform(image, np.eye(2), order=1, output=np.empty((4, 5)))


def test_explicit_positional_order_is_still_supported() -> None:
    image = np.arange(6.0).reshape(2, 3)
    coords = [[0.5], [1.0]]
    _assert_identical(
        rust.map_coordinates(image, coords, None, 1, "nearest"),
        scipy.map_coordinates(image, coords, order=1, mode="nearest"),
    )
    _assert_identical(
        rust.affine_transform(image, np.eye(2), 0.5, None, None, 0, "nearest"),
        scipy.affine_transform(image, np.eye(2), 0.5, order=0, mode="nearest"),
    )


def test_complex_coordinates_raise() -> None:
    # SciPy raises; casting to float64 would drop the imaginary parts without notice.
    with pytest.raises(InvalidInputError):
        rust.map_coordinates(np.arange(4.0), [[1 + 3j, 2.5 + 1j]], order=1)


def test_unallocatable_output_shape_raises_memory_error() -> None:
    # 2**61 float64 values exceed the address space, so nothing is allocated.
    with pytest.raises(MemoryError):
        rust.affine_transform(np.zeros((2, 2)), np.eye(2), output_shape=(2**40, 2**21), order=1)


@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("prefilter", [True, False])
@pytest.mark.parametrize("shape", [(1,), (2,), (7,), (4, 5), (7, 4, 5)])
def test_cubic_default_matches_scipy(
    shape: tuple[int, ...], mode: str, prefilter: bool
) -> None:
    rng = np.random.default_rng(42)
    image = rng.normal(size=shape)[::-1]
    coords = _coordinates(shape, (100,), rng, nan=False)
    _assert_identical(
        rust.map_coordinates(image, coords, mode=mode, prefilter=prefilter),
        scipy.map_coordinates(image, coords, mode=mode, prefilter=prefilter),
    )
    for matrix in [np.eye(len(shape)), np.ones(len(shape))]:
        _assert_identical(
            rust.affine_transform(image, matrix, 0.125, mode=mode, prefilter=prefilter),
            scipy.affine_transform(image, matrix, 0.125, mode=mode, prefilter=prefilter),
        )


def test_cubic_padding_overflow_is_refused() -> None:
    with pytest.raises(MemoryError, match="coefficient grid"):
        rust.map_coordinates(np.ones((1,) * 15), np.zeros((15, 1)), mode="nearest")
