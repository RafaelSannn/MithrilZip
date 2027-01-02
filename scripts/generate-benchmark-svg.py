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
    ("Cold listing (10,000 files, .zip)", 8.5, 72.9, None, 8.61),
    ("Small-file extract (5,000 files, .zip)", 43.5, 296.3, 402.6, 6.81),
    ("Large extract (256 MiB, .zip)", 28.4, 523.4, 422.4, 18.45),
    ("Large extract (256 MiB, .tar.zst)", 172.6, 246.5, 341.1, 1.43),
    ("Quick Preview (50 reads, 5k .zip)", 1.3, 154.0, None, 120.59),
    ("Cold listing (10,000 files, .7z)", 10.6, 39.2, None, 3.70),
    ("Preview (25 reads, .7z non-solid)", 6.8, 24.4, None, 3.62),
    ("Preview (5 reads, .7z solid)", 675.7, 639.7, None, 0.95),
    ("Extract (64 MiB, .7z solid)", 461.3, 354.8, None, 0.77),
    ("Extract (16 MiB, .7z non-solid)", 14.7, 96.1, None, 6.52),
    ("Cold listing (500 files, .iso)", 0.7, 2.5, None, 3.68),
    ("Extract (32 MiB, .iso)", 21.6, 17.8, None, 0.82),
    ("Preview (25 reads, .iso)", 0.7, 19.6, None, 26.99),
    ("Cold listing (250 files, .deb)", 13.4, 30.0, None, 2.24),
    ("Extract (16 MiB, .deb)", 32.4, 30.8, None, 0.95),
    ("Preview (10 reads, .deb)", 59.3, 302.8, None, 5.11),
    ("Cold listing (64 files, .cab)", 0.1, 0.9, None, 6.99),
    ("Extract (8 files, .cab native)", 47.2, 19.8, None, 0.42),
    ("Extract (64 files, .cab 7zz)", 24.9, 20.2, None, 0.81),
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
