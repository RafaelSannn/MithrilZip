#!/usr/bin/env python3
"""Deterministically generate light & dark SVG benchmark charts from ./scripts/benchmark.sh results."""
from pathlib import Path

ENV = {
    "version": "v0.11.3",
    "os": "CachyOS Linux",
    "cpu": "AMD Ryzen 7 5700X (16T)",
    "runs": 5,
    "binary_mib": 16.64,
}

# Exact median latencies (ms) and official speedups measured via `./scripts/benchmark.sh` on v0.11.3
# (1 warmup + 5 timed runs, --release, 7-Zip 26.06, KDE ark 26.12.0).
ROWS = [
    ("Cold listing (10,000 files, .zip)", 7.9, 72.6, None, 9.20),
    ("Small-file extract (5,000 files, .zip)", 42.9, 288.1, 404.7, 6.71),
    ("Large extract (256 MiB, .zip)", 29.0, 521.9, 416.5, 17.99),
    ("Large extract (256 MiB, .tar.zst)", 166.9, 255.4, 344.3, 1.53),
    ("Quick Preview (50 reads, 5k .zip)", 1.3, 151.1, None, 112.44),
    ("Cold listing (10,000 files, .7z)", 10.4, 39.3, None, 3.77),
    ("Preview (25 reads, .7z non-solid)", 6.9, 23.6, None, 3.43),
    ("Preview (5 reads, .7z solid)", 686.0, 666.0, None, 0.97),
    ("Extract (64 MiB, .7z solid)", 468.4, 368.3, None, 0.79),
    ("Extract (16 MiB, .7z non-solid)", 14.7, 96.2, None, 6.54),
]


def render_svg(theme: str) -> str:
    dark = theme == "dark"
    bg = "#0d1117" if dark else "#ffffff"
    card = "#161b22" if dark else "#f6f8fa"
    border = "#30363d" if dark else "#d0d7de"
    text = "#e6edf3" if dark else "#1f2328"
    muted = "#8b949e" if dark else "#656d76"
    grid = "#21262d" if dark else "#eaeef2"

    c_native = "#3fb950" if dark else "#1a7f37"
    c_7zz = "#58a6ff" if dark else "#0969da"
    c_ark = "#d29922" if dark else "#9a6700"

    width = 900
    pad_x = 28
    top_y = 84
    row_h = 84
    height = top_y + len(ROWS) * row_h + 52
    bar_x = 276
    max_bar_w = 430

    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-label="MithrilZip {ENV["version"]} Benchmark Comparison">',
        f'  <rect width="{width}" height="{height}" rx="12" fill="{bg}" stroke="{border}" stroke-width="1"/>',
        f'  <text x="{pad_x}" y="34" fill="{text}" font-family="ui-sans-serif, system-ui, -apple-system, Segoe UI, sans-serif" font-size="18" font-weight="700">MithrilZip {ENV["version"]} — Hybrid Engine Latency (lower is faster)</text>',
        f'  <text x="{pad_x}" y="54" fill="{muted}" font-family="ui-sans-serif, system-ui, -apple-system, Segoe UI, sans-serif" font-size="12">{ENV["cpu"]} · {ENV["os"]} · Median of {ENV["runs"]} runs (+1 warmup) · Release binary: {ENV["binary_mib"]:.2f} MiB</text>',
        f'  <rect x="{width - 332}" y="22" width="12" height="12" rx="3" fill="{c_native}"/>',
        f'  <text x="{width - 314}" y="32" fill="{text}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="12" font-weight="600">MithrilZip Native</text>',
        f'  <rect x="{width - 196}" y="22" width="12" height="12" rx="3" fill="{c_7zz}"/>',
        f'  <text x="{width - 178}" y="32" fill="{text}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="12">7zz 26.06</text>',
        f'  <rect x="{width - 108}" y="22" width="12" height="12" rx="3" fill="{c_ark}"/>',
        f'  <text x="{width - 90}" y="32" fill="{text}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="12">ark -b</text>',
    ]

    for i, (label, v_nat, v_7z, v_ark, ratio) in enumerate(ROWS):
        y = top_y + i * row_h
        vals = [v for v in (v_nat, v_7z, v_ark) if v is not None]
        local_max = max(vals) if vals else 1.0

        parts.append(
            f'  <rect x="{pad_x}" y="{y - 10}" width="{width - 2 * pad_x}" height="{row_h - 10}" rx="8" fill="{card}" stroke="{grid}" stroke-width="1"/>'
        )
        parts.append(
            f'  <text x="{pad_x + 14}" y="{y + 20}" fill="{text}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="13" font-weight="600">{label}</text>'
        )
        badge_txt = f"{ratio:.2f}x vs 7zz"
        badge_col = c_native if ratio >= 1.0 else muted
        parts.append(
            f'  <text x="{pad_x + 14}" y="{y + 40}" fill="{badge_col}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="12" font-weight="600">{badge_txt}</text>'
        )

        bars = [("MithrilZip", v_nat, c_native), ("7zz", v_7z, c_7zz)]
        if v_ark is not None:
            bars.append(("ark -b", v_ark, c_ark))

        bar_h = 14 if len(bars) == 3 else 18
        gap = 5 if len(bars) == 3 else 8
        start_by = y + 2 if len(bars) == 3 else y + 8

        for j, (b_lbl, val, col) in enumerate(bars):
            by = start_by + j * (bar_h + gap)
            bw = max(4.0, (val / local_max) * max_bar_w)
            parts.append(
                f'  <rect x="{bar_x}" y="{by}" width="{bw:.1f}" height="{bar_h}" rx="4" fill="{col}"/>'
            )
            parts.append(
                f'  <text x="{bar_x + bw + 8:.1f}" y="{by + bar_h - 3}" fill="{text}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="11.5">{val:.1f} ms ({b_lbl})</text>'
            )

    parts.append(
        f'  <text x="{pad_x}" y="{height - 18}" fill="{muted}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="11">Reproduce: ./scripts/benchmark.sh · MithrilZip timings include Zip-Slip, symlink, BombGuardReader, CRC-32, and post-extract verification.</text>'
    )
    parts.append("</svg>")
    return "\n".join(parts) + "\n"


def main() -> None:
    out_dir = Path("docs/assets")
    out_dir.mkdir(parents=True, exist_ok=True)
    for theme in ("dark", "light"):
        dest = out_dir / f"benchmark-{theme}.svg"
        dest.write_text(render_svg(theme), encoding="utf-8")
        print(f"Wrote {dest} ({dest.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
