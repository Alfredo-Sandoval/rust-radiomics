"""Bounded, ordered ROI extraction across independent cases."""

import os
from collections import deque
from collections.abc import Callable, Iterable, Iterator, Mapping, Sized
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import dataclass
from itertools import islice
from pathlib import Path
from threading import Lock
from typing import Literal, TypedDict, Unpack, cast, overload

import numpy as np

from rustradiomics import _native
from rustradiomics._results import Result
from rustradiomics._types import HostArray
from rustradiomics._workflows import extract, extract_files
from rustradiomics.config.parameters import (
    ExtractionParameters,
    FileParameters,
    load_params,
    parse_params,
)
from rustradiomics.config.settings import Settings
from rustradiomics.config.spatial import ImageSettings
from rustradiomics.config.transforms import TransformSettings
from rustradiomics.errors import InvalidInputError

type _Path = str | os.PathLike[str]
type BatchCase = (
    tuple[_Path, _Path]
    | tuple[HostArray, HostArray]
    | tuple[HostArray, HostArray, tuple[float, ...]]
)


@dataclass(frozen=True)
class BatchFailure:
    """One failed case, without a traceback retaining the input arrays."""

    index: int
    case_id: str | None
    error_type: str
    message: str


type _Outcome = Result[float] | BatchFailure
type _Job = tuple[int, str | None, BatchCase]


class _Options(TypedDict, total=False):
    max_workers: int
    settings: Settings | None
    transforms: TransformSettings | None
    spacing: tuple[float, ...] | None
    image_settings: ImageSettings | None
    params: FileParameters | None


def _ordered[T, U](items: Iterable[T], run: Callable[[T], U], workers: int) -> Iterator[U]:
    if workers == 1:
        yield from map(run, items)
        return
    # Executor.map in Python 3.13 eagerly consumes the entire input iterator.
    source = iter(items)
    pending: deque[Future[U]] = deque()
    with ThreadPoolExecutor(max_workers=workers) as pool:
        try:
            for item in islice(source, workers):
                pending.append(pool.submit(run, item))
            while pending:
                yield pending.popleft().result()
                for item in source:
                    pending.append(pool.submit(run, item))
                    break
        finally:
            for future in pending:
                future.cancel()


@overload
def extract_batch(
    cases: Mapping[str, BatchCase],
    *,
    on_error: Literal["raise"] = "raise",
    **options: Unpack[_Options],
) -> dict[str, Result[float]]: ...
@overload
def extract_batch(
    cases: Mapping[str, BatchCase],
    *,
    on_error: Literal["collect", "raise"],
    **options: Unpack[_Options],
) -> dict[str, _Outcome]: ...
@overload
def extract_batch(
    cases: Iterable[BatchCase], *, on_error: Literal["raise"] = "raise", **options: Unpack[_Options]
) -> tuple[Result[float], ...]: ...
@overload
def extract_batch(
    cases: Iterable[BatchCase],
    *,
    on_error: Literal["collect", "raise"],
    **options: Unpack[_Options],
) -> tuple[_Outcome, ...]: ...
def extract_batch(
    cases: Mapping[str, BatchCase] | Iterable[BatchCase],
    *,
    settings: Settings | None = None,
    transforms: TransformSettings | None = None,
    spacing: tuple[float, ...] | None = None,
    image_settings: ImageSettings | None = None,
    params: FileParameters | None = None,
    max_workers: int = 1,
    on_error: Literal["raise", "collect"] = "raise",
) -> Mapping[str, _Outcome] | tuple[_Outcome, ...]:
    """Extract ROI features for an iterable of pairs or a mapping keyed by case ID.

    Each case is (image, mask) with two arrays or two file paths. Arrays can
    include a third item giving per-case spacing in NumPy order. File inputs
    always use their own geometry. Results follow input order, as a tuple for
    iterables or a dict for mappings. At most max_workers cases are in flight.

    By default the first failure in input order raises with a case note.
    Use on_error="collect" to keep a BatchFailure in each failed position.
    """
    if type(max_workers) is not int or max_workers < 1:
        raise InvalidInputError("max_workers must be a positive integer")
    if on_error not in ("raise", "collect"):
        raise InvalidInputError("on_error must be 'raise' or 'collect'")
    if params is not None and any(x is not None for x in (settings, transforms, image_settings)):
        raise InvalidInputError(
            "params cannot be combined with settings, image_settings or transforms"
        )
    if spacing is not None and (image_settings is not None or params is not None):
        raise InvalidInputError("spacing cannot be combined with file-only options")
    # Read the document once, then validate once per input rank in mixed datasets.
    document = None
    if params is not None and not isinstance(params, ExtractionParameters):
        document = load_params(Path(params).expanduser())
    parsed: dict[int, ExtractionParameters] = {}
    lock = Lock()

    def compute(item: object) -> Result[float]:
        if not isinstance(item, (tuple, list)) or len(cast(Sized, item)) not in (2, 3):
            raise InvalidInputError("expected (image, mask) or (image, mask, spacing)")
        case = cast(BatchCase, item)
        image, mask = case[:2]
        if isinstance(image, np.ndarray) and isinstance(mask, np.ndarray):
            if params is not None or image_settings is not None:
                raise InvalidInputError("params and image_settings require file inputs")
            axes = case[2] if len(case) == 3 else spacing
            return extract(image, mask, spacing=axes, settings=settings, transforms=transforms)
        if not isinstance(image, (str, os.PathLike)) or not isinstance(mask, (str, os.PathLike)):
            raise InvalidInputError("image and mask must both be arrays or both be paths")
        if len(case) != 2 or spacing is not None:
            raise InvalidInputError("file inputs read spacing from the image")
        options = params
        if document is not None:
            ndim = _native.image_ndim(Path(image).expanduser())
            with lock:
                if ndim not in parsed:
                    parsed[ndim] = parse_params(document, ndim=ndim)
                options = parsed[ndim]
        return extract_files(
            image,
            mask,
            params=options,
            settings=settings,
            image_settings=image_settings,
            transforms=transforms,
        )

    def run(job: _Job) -> _Outcome:
        index, name, case = job
        try:
            return compute(case)
        except (ValueError, TypeError, OSError, RuntimeError, ImportError, OverflowError) as exc:
            if on_error == "raise":
                label = f" ({name!r})" if name is not None else ""
                exc.add_note(f"extract_batch case {index}{label}")
                raise
            return BatchFailure(index, name, type(exc).__name__, str(exc))

    if isinstance(cases, Mapping):
        named = cast("Mapping[str, BatchCase]", cases)
        names = tuple(named)
        if any(type(name) is not str or not name for name in names):
            raise InvalidInputError("case IDs must be nonempty strings")
        jobs = ((i, name, named[name]) for i, name in enumerate(names))
        return dict(zip(names, _ordered(jobs, run, max_workers), strict=True))
    if isinstance(cases, (str, bytes, np.ndarray)):
        raise InvalidInputError("cases must contain image and mask pairs")
    items = ((i, None, case) for i, case in enumerate(cases))
    return tuple(_ordered(items, run, max_workers))
