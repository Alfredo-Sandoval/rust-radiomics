"""Inputs for timing `rustradiomics.ndimage` against `scipy.ndimage` with perfkit.

Each function returns one perfkit case: the arguments of one Radium or RadNN call site,
on synthetic data of clinical size. Time the two implementations of a function on the
same case with a perfkit pair, from the repository root:

    perfkit benchmark pair init --output pair.json --id label_organ_face \\
        --variant "scipy=perfkit benchmark call scipy.ndimage:label \\
            --inputs benchmarks.ndimage_cases:label_organ_face --python PYTHON" \\
        --variant "rust=perfkit benchmark call rustradiomics.ndimage:label \\
            --inputs benchmarks.ndimage_cases:label_organ_face --python PYTHON"
    perfkit benchmark pair run pair.json

where PYTHON is `crates/radiomics-py/.venv/bin/python`. Volumes are (z, y, x) with
300 x 512 x 512 voxels unless a case says otherwise; no case needs more than 2 GB.
"""

from functools import cache

import numpy as np
from numpy.typing import NDArray

SHAPE = (300, 512, 512)


def _grid(shape: tuple[int, ...]) -> list[NDArray[np.float32]]:
    """Coordinates scaled to [-1, 1] along each axis, broadcastable to `shape`."""
    axes = [np.linspace(-1.0, 1.0, n, dtype=np.float32) for n in shape]
    return list(np.meshgrid(*axes, indexing="ij", sparse=True))


def _ellipsoid(shape: tuple[int, ...], center: tuple[float, ...], radii: tuple[float, ...]):
    grid = _grid(shape)
    return sum(((g - c) / r) ** 2 for g, c, r in zip(grid, center, radii, strict=True)) <= 1.0


@cache
def _ct() -> NDArray[np.int16]:
    """Air, a soft-tissue body, a liver-like organ and a spine, with noise."""
    rng = np.random.default_rng(0)
    volume = np.full(SHAPE, -1000, dtype=np.int16)
    volume[_ellipsoid(SHAPE, (0.0, 0.0, 0.0), (1.1, 0.8, 0.9))] = 40
    volume[_ellipsoid(SHAPE, (0.1, -0.1, -0.35), (0.5, 0.35, 0.35))] = 60
    volume[_ellipsoid(SHAPE, (0.0, 0.55, 0.0), (1.2, 0.12, 0.12))] = 700
    volume += rng.integers(-20, 21, size=SHAPE, dtype=np.int16)
    return volume


@cache
def _labels() -> NDArray[np.uint8]:
    """Five organ labels inside the body."""
    labels = np.zeros(SHAPE, dtype=np.uint8)
    organs = [
        ((0.1, -0.1, -0.35), (0.5, 0.35, 0.35)),
        ((0.0, 0.55, 0.0), (1.2, 0.12, 0.12)),
        ((0.2, -0.2, 0.4), (0.25, 0.2, 0.2)),
        ((-0.3, 0.1, 0.45), (0.2, 0.15, 0.12)),
        ((-0.3, 0.1, -0.5), (0.2, 0.15, 0.12)),
    ]
    for value, (center, radii) in enumerate(organs, start=1):
        labels[_ellipsoid(SHAPE, center, radii)] = value
    return labels


def _plane(shape: tuple[int, ...], pixels: int = 512) -> NDArray[np.float64]:
    """Voxel coordinates (3, pixels, pixels) of an oblique plane through the volume center.

    The plane is tilted about two axes, so its corners leave the volume as an oblique
    reslice in the viewer does.
    """
    tilt, turn = np.deg2rad(25.0), np.deg2rad(35.0)
    u = np.array([np.sin(tilt), np.cos(tilt) * np.sin(turn), np.cos(tilt) * np.cos(turn)])
    v = np.cross(u, [1.0, 0.0, 0.0])
    v /= np.linalg.norm(v)
    w = np.cross(u, v)
    steps = np.arange(pixels, dtype=np.float64) - (pixels - 1) / 2
    center = (np.asarray(shape, dtype=np.float64) - 1) / 2
    return (
        center[:, None, None]
        + v[:, None, None] * steps[None, :, None]
        + w[:, None, None] * steps[None, None, :]
    )


def _blob_2d(seed: int) -> NDArray[np.bool_]:
    """A 512 x 512 organ outline with interior holes and edge-touching fill."""
    rng = np.random.default_rng(seed)
    shape = (512, 512)
    mask = _ellipsoid(shape, (0.0, 0.0), (0.7, 0.55)) & ~_ellipsoid(shape, (0.05, 0.1), (0.15, 0.1))
    mask &= rng.random(shape) > 0.02
    mask[:, :8] = True
    return mask


def map_coordinates_nearest_float32() -> dict[str, object]:
    """Fusion and dose sampling: one oblique plane, order 1, edge clamping."""
    volume = _ct()
    kwargs = {"output": np.float32, "order": 1, "mode": "nearest", "prefilter": False}
    return {"name": "plane-512-int16", "args": [volume, _plane(volume.shape)], "kwargs": kwargs}


def map_coordinates_constant_nan() -> dict[str, object]:
    """Oblique reslicing of an image: order 1, NaN outside the volume."""
    volume = _ct()
    kwargs = {
        "output": np.float64,
        "order": 1,
        "mode": "constant",
        "cval": np.nan,
        "prefilter": False,
    }
    return {"name": "plane-512-int16", "args": [volume, _plane(volume.shape)], "kwargs": kwargs}


def map_coordinates_labels() -> dict[str, object]:
    """Oblique reslicing of a label volume: nearest label, 0 outside."""
    labels = _labels()
    kwargs = {"order": 0, "mode": "constant", "cval": 0, "prefilter": False}
    return {"name": "plane-512-uint8", "args": [labels, _plane(labels.shape)], "kwargs": kwargs}


def _affine_case(volume: NDArray[np.generic], order: int, cval: float) -> dict[str, object]:
    """Resample a 200 x 256 x 256 grid onto the 300 x 512 x 512 grid, as RadNN's NIfTI
    reader does when it aligns an image to a target affine."""
    source = volume[::2, ::2, ::2][:200]
    scale = np.diag([200 / 300, 0.5, 0.5])
    rotation = np.array(
        [[1.0, 0.0, 0.0], [0.0, np.cos(0.1), -np.sin(0.1)], [0.0, np.sin(0.1), np.cos(0.1)]]
    )
    matrix = scale @ rotation
    offset = np.array([0.0, 12.0, -12.0])
    kwargs = {
        "offset": offset,
        "output_shape": SHAPE,
        "output": source.dtype,
        "order": order,
        "cval": cval,
    }
    return {"name": f"order{order}-{source.dtype}", "args": [source, matrix], "kwargs": kwargs}


def affine_transform_order1() -> dict[str, object]:
    """Image resampling to a target grid, linear, CT air outside."""
    return _affine_case(_ct(), order=1, cval=-1024)


def affine_transform_labels() -> dict[str, object]:
    """Label resampling to a target grid, nearest, 0 outside."""
    return _affine_case(_labels(), order=0, cval=0)


def edt_2d() -> dict[str, object]:
    """Slice interpolation: signed distance of a padded 512 x 512 mask, isotropic pixels."""
    mask = np.pad(_blob_2d(1), 1)
    return {"name": "512x512", "args": [mask], "kwargs": {"sampling": (0.7, 0.7)}}


def edt_3d() -> dict[str, object]:
    """Distance inside a 200 x 256 x 256 organ mask with thick slices."""
    mask = _labels()[:200, ::2, ::2] == 1
    return {"name": "200x256x256", "args": [mask], "kwargs": {"sampling": (2.5, 0.8, 0.8)}}


def gaussian_filter1d_volume() -> dict[str, object]:
    """Smoothing along the last axis of a 192 x 192 x 192 float32 volume."""
    volume = _ct()[:192, :192, :192].astype(np.float32)
    kwargs = {"axis": -1, "mode": "constant", "cval": 0.0}
    return {"name": "192-cube-float32", "args": [volume, 2.0], "kwargs": kwargs}


def label_organ_face() -> dict[str, object]:
    """Connected components of an organ mask with speckle, face connectivity."""
    mask = (_labels() == 1) | (np.random.default_rng(2).random(SHAPE) > 0.995)
    return {"name": "organ-speckle", "args": [mask], "kwargs": {}}


def label_random_full() -> dict[str, object]:
    """Connected components of a 30 % random mask, full connectivity: many tangled
    components, the worst case for the merge step."""
    mask = np.random.default_rng(3).random(SHAPE) < 0.3
    structure = np.ones((3, 3, 3), dtype=bool)
    return {"name": "random-30", "args": [mask], "kwargs": {"structure": structure}}


def find_objects_labels() -> dict[str, object]:
    """Bounding boxes of 100 labeled boxes in an int32 volume."""
    rng = np.random.default_rng(4)
    labels = np.zeros(SHAPE, dtype=np.int32)
    for value in range(1, 101):
        corner = rng.integers(0, np.asarray(SHAPE) - 40)
        size = rng.integers(4, 40, size=3)
        labels[tuple(slice(c, c + s) for c, s in zip(corner, size, strict=True))] = value
    return {"name": "100-boxes", "args": [labels], "kwargs": {}}


def fill_holes_2d() -> dict[str, object]:
    """Hole filling within one segmentation slice."""
    return {"name": "512x512", "args": [_blob_2d(5)], "kwargs": {}}


def fill_holes_3d() -> dict[str, object]:
    """nnU-Net cropping: fill the nonzero mask of a 200 x 256 x 256 image."""
    mask = _ct()[:200, ::2, ::2] > -1000
    return {"name": "200x256x256", "args": [mask], "kwargs": {}}


def propagation_2d() -> dict[str, object]:
    """Padding display: grow edge seeds through pixels equal to the padding value."""
    frame = _blob_2d(6)
    candidates = ~frame
    seeds = np.zeros_like(candidates)
    seeds[[0, -1], :] = candidates[[0, -1], :]
    seeds[:, [0, -1]] = candidates[:, [0, -1]]
    return {"name": "512x512", "args": [seeds], "kwargs": {"mask": candidates}}


def opening_2d() -> dict[str, object]:
    """Body detection on a thumbnail: opening with two iterations."""
    return {"name": "512x512", "args": [_blob_2d(7)], "kwargs": {"iterations": 2}}
