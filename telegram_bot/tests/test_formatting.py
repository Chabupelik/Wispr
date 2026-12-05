from __future__ import annotations

import pytest

from app.utils.formatting import (
    compute_period_bounds,
    format_bytes,
    format_msk_datetime,
    parse_msk_period_to_utc_iso,
)


def test_format_bytes() -> None:
    assert format_bytes(512) == "512 B"
    assert format_bytes(2048) == "2.0 KB"
    assert format_bytes(3 * 1024 * 1024) == "3.0 MB"


def test_format_msk_datetime_and_custom_period() -> None:
    assert format_msk_datetime("2026-12-05T00:00:00Z") == "05.12.2026 03:00:00"
    start_iso, end_iso = parse_msk_period_to_utc_iso("25.08.2026 18:00 - 25.08.2026 19:00")
    assert start_iso == "2026-08-25T15:00:00Z"
    assert end_iso == "2026-08-25T16:00:00Z"
    with pytest.raises(ValueError):
        parse_msk_period_to_utc_iso("bad-input")


def test_compute_period_bounds() -> None:
    assert compute_period_bounds("all") == (None, None)
    start, end = compute_period_bounds("today")
    assert start and start.endswith("Z")
    assert end and end.endswith("Z")
