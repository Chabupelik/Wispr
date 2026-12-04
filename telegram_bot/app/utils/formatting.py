from __future__ import annotations

from datetime import datetime, timedelta, timezone


def format_bytes(size_bytes: int | float) -> str:
    b = float(size_bytes or 0)
    if b < 1024:
        return f"{int(b)} B"
    if b < 1024 * 1024:
        return f"{b / 1024:.1f} KB"
    if b < 1024 * 1024 * 1024:
        return f"{b / (1024 * 1024):.1f} MB"
    return f"{b / (1024 * 1024 * 1024):.2f} GB"


def format_msk_datetime(raw_date: str | None) -> str:
    value = str(raw_date or "")
    try:
        dt = datetime.fromisoformat(value.replace("Z", "+00:00"))
        dt_msk = dt + timedelta(hours=3)
        return dt_msk.strftime("%d.%m.%Y %H:%M:%S")
    except Exception:
        if "T" in value:
            parts = value.split("T", 1)
            return f"{parts[0]} {parts[1][:5]}"
        return value[:16]


def compute_period_bounds(period: str) -> tuple[str | None, str | None]:
    now_utc = datetime.now(timezone.utc)
    now_msk = now_utc + timedelta(hours=3)

    if period == "today":
        start_msk = now_msk.replace(hour=0, minute=0, second=0, microsecond=0)
        start_utc = start_msk - timedelta(hours=3)
        end_utc = start_utc + timedelta(days=1)
        return (
            start_utc.isoformat().replace("+00:00", "Z"),
            end_utc.isoformat().replace("+00:00", "Z"),
        )

    if period == "yesterday":
        start_msk = now_msk.replace(hour=0, minute=0, second=0, microsecond=0) - timedelta(days=1)
        start_utc = start_msk - timedelta(hours=3)
        end_utc = start_utc + timedelta(days=1)
        return (
            start_utc.isoformat().replace("+00:00", "Z"),
            end_utc.isoformat().replace("+00:00", "Z"),
        )

    return None, None


def parse_msk_period_to_utc_iso(text: str) -> tuple[str, str]:
    parts = text.strip().split("-")
    if len(parts) != 2:
        raise ValueError("Expected 'DD.MM.YYYY HH:MM - DD.MM.YYYY HH:MM'")

    start_msk = datetime.strptime(parts[0].strip(), "%d.%m.%Y %H:%M")
    end_msk = datetime.strptime(parts[1].strip(), "%d.%m.%Y %H:%M")

    start_utc = (start_msk - timedelta(hours=3)).replace(tzinfo=timezone.utc)
    end_utc = (end_msk - timedelta(hours=3)).replace(tzinfo=timezone.utc)
    return (
        start_utc.isoformat().replace("+00:00", "Z"),
        end_utc.isoformat().replace("+00:00", "Z"),
    )
