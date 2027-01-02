#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BENCH_DIR="${MITHRILZIP_BENCH_DIR:-/tmp/mithrilzip-bench}"
RUNS="${MITHRILZIP_BENCH_RUNS:-5}"
CARGO_CMD="${CARGO_CMD:-cargo +stable}"

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo not found in PATH" >&2
  exit 1
fi
if ! $CARGO_CMD --version >/dev/null 2>&1; then
  CARGO_CMD="cargo"
fi

# Discover 7zz / 7z
SEVEN_Z="${MITHRILZIP_7ZIP:-}"
if [[ -z "$SEVEN_Z" || ! -x "$SEVEN_Z" ]]; then
  for cand in "$HOME/.local/lib/mithrilzip/engine/7zz" "$(command -v 7zz || true)" "$(command -v 7z || true)"; do
    if [[ -n "$cand" && -x "$cand" ]]; then
      SEVEN_Z="$cand"
      break
    fi
  done
fi
if [[ -z "$SEVEN_Z" || ! -x "$SEVEN_Z" ]]; then
  echo "7zz/7z not found. Set MITHRILZIP_7ZIP or install 7zz." >&2
  exit 1
fi
export MITHRILZIP_7ZIP="$SEVEN_Z"

ARK_BIN="$(command -v ark || true)"

cleanup() {
  rm -rf "$BENCH_DIR"
}
trap cleanup EXIT

echo "Building bench_engine (--release)..." >&2
(cd "$ROOT" && $CARGO_CMD build --locked --release --example bench_engine) >&2
BENCH_BIN="$ROOT/target/release/examples/bench_engine"

rm -rf "$BENCH_DIR"
mkdir -p "$BENCH_DIR"

echo "Generating deterministic corpus in $BENCH_DIR..." >&2
"$BENCH_BIN" generate "$BENCH_DIR" >&2

export BENCH_BIN BENCH_DIR SEVEN_Z ARK_BIN RUNS CARGO_CMD

python3 - <<'PY'
import os, platform, shutil, statistics, subprocess, time

bench_bin = os.environ["BENCH_BIN"]
bench_dir = os.environ["BENCH_DIR"]
seven_z = os.environ["SEVEN_Z"]
ark_bin = os.environ.get("ARK_BIN", "")
runs = int(os.environ.get("RUNS", "5"))
cargo_cmd = os.environ["CARGO_CMD"]

def cmd_out(cmd):
    try:
        return subprocess.check_output(cmd, stderr=subprocess.STDOUT, text=True).strip()
    except Exception:
        return "N/A"

def cpu_model():
    try:
        with open("/proc/cpuinfo") as f:
            for line in f:
                if line.startswith("model name"):
                    return line.split(":", 1)[1].strip()
    except Exception:
        pass
    return platform.processor() or "Unknown"

def ram_gib():
    try:
        with open("/proc/meminfo") as f:
            for line in f:
                if line.startswith("MemTotal:"):
                    kb = int(line.split()[1])
                    return f"{kb / (1024 * 1024):.1f} GiB"
    except Exception:
        pass
    return "Unknown"

def os_pretty():
    try:
        with open("/etc/os-release") as f:
            for line in f:
                if line.startswith("PRETTY_NAME="):
                    return line.split("=", 1)[1].strip().strip('"')
    except Exception:
        pass
    return platform.platform()

def measure_ms(fn):
    # 1 warmup + N measured runs
    fn()
    samples = []
    for _ in range(runs):
        samples.append(fn())
    return {
        "median": statistics.median(samples),
        "min": min(samples),
        "max": max(samples),
        "samples": samples,
    }

def run_timed_cmd(cmd):
    t0 = time.perf_counter()
    subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    return (time.perf_counter() - t0) * 1000.0

def run_internal_ms(cmd):
    out = subprocess.check_output(cmd, text=True).strip()
    return float(out.splitlines()[-1])

def fresh_dir(name):
    p = os.path.join(bench_dir, name)
    if os.path.exists(p):
        shutil.rmtree(p)
    os.makedirs(p, exist_ok=True)
    return p

def run_extract_native(arc, tag):
    def _run():
        d = fresh_dir(f"out_native_{tag}")
        return run_internal_ms([bench_bin, "extract-native", arc, d])
    return measure_ms(_run)

def run_extract_7z_native(arc, tag):
    def _run():
        d = fresh_dir(f"out_7znative_{tag}")
        return run_internal_ms([bench_bin, "extract-7z-native", arc, d])
    return measure_ms(_run)

def run_extract_7z_zip(arc, tag):
    def _run():
        d = fresh_dir(f"out_7z_{tag}")
        return run_timed_cmd([seven_z, "x", "-y", f"-o{d}", "--", arc])
    return measure_ms(_run)

def run_extract_7z_tar_zst(arc, tag):
    def _run():
        d = fresh_dir(f"out_7z_{tag}")
        t0 = time.perf_counter()
        p1 = subprocess.Popen([seven_z, "x", "-so", "-y", "--", arc], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        p2 = subprocess.Popen([seven_z, "x", "-si", "-ttar", "-y", f"-o{d}"], stdin=p1.stdout, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        p1.stdout.close()
        rc2 = p2.wait()
        rc1 = p1.wait()
        if rc1 != 0 or rc2 != 0:
            raise RuntimeError(f"7zz tar.zst pipe failed: {rc1}, {rc2}")
        return (time.perf_counter() - t0) * 1000.0
    return measure_ms(_run)

def run_list_7z_deb(arc):
    def _run():
        t0 = time.perf_counter()
        p1 = subprocess.Popen([seven_z, "x", "-so", "-y", "--", arc], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        p2 = subprocess.Popen([seven_z, "l", "-si", "-ttar", "-slt"], stdin=p1.stdout, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        p1.stdout.close()
        rc2 = p2.wait()
        rc1 = p1.wait()
        if rc1 != 0 or rc2 != 0:
            raise RuntimeError(f"7zz deb list pipe failed: {rc1}, {rc2}")
        return (time.perf_counter() - t0) * 1000.0
    return measure_ms(_run)

def run_extract_7z_deb(arc, tag):
    def _run():
        d = fresh_dir(f"out_7z_{tag}")
        t0 = time.perf_counter()
        p1 = subprocess.Popen([seven_z, "x", "-so", "-y", "--", arc], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        p2 = subprocess.Popen([seven_z, "x", "-si", "-ttar", "-y", f"-o{d}"], stdin=p1.stdout, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        p1.stdout.close()
        rc2 = p2.wait()
        rc1 = p1.wait()
        if rc1 != 0 or rc2 != 0:
            raise RuntimeError(f"7zz deb extract pipe failed: {rc1}, {rc2}")
        return (time.perf_counter() - t0) * 1000.0
    return measure_ms(_run)

def run_extract_ark(arc, tag):
    if not ark_bin:
        return None
    env = os.environ.copy()
    env.setdefault("QT_QPA_PLATFORM", "offscreen")
    def _run():
        d = fresh_dir(f"out_ark_{tag}")
        t0 = time.perf_counter()
        subprocess.run([ark_bin, "-b", "-o", d, arc], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        return (time.perf_counter() - t0) * 1000.0
    try:
        return measure_ms(_run)
    except Exception:
        return None

cold_10k = os.path.join(bench_dir, "cold_10k.zip")
small_5k = os.path.join(bench_dir, "small_5k.zip")
large_zip = os.path.join(bench_dir, "large_250mb.zip")
large_tzst = os.path.join(bench_dir, "large_250mb.tar.zst")
cold_10k_7z = os.path.join(bench_dir, "cold_10k.7z")
solid_7z = os.path.join(bench_dir, "solid_lzma2.7z")
nonsolid_7z = os.path.join(bench_dir, "nonsolid_lzma2.7z")
disc_iso = os.path.join(bench_dir, "disc_32mb.iso")
pkg_deb = os.path.join(bench_dir, "pkg_16mb.deb")
native_cab = os.path.join(bench_dir, "native_8files.cab")
solid_cab = os.path.join(bench_dir, "solid_64files.cab")

s1_native = measure_ms(lambda: run_internal_ms([bench_bin, "list-native", cold_10k]))
s1_7z = measure_ms(lambda: run_timed_cmd([seven_z, "l", "-slt", "--", cold_10k]))

s2_native = run_extract_native(small_5k, "small5k")
s2_7z = run_extract_7z_zip(small_5k, "small5k")
s2_ark = run_extract_ark(small_5k, "small5k")

s3a_native = run_extract_native(large_zip, "large_zip")
s3a_7z = run_extract_7z_zip(large_zip, "large_zip")
s3a_ark = run_extract_ark(large_zip, "large_zip")

s3b_native = run_extract_native(large_tzst, "large_tzst")
s3b_7z = run_extract_7z_tar_zst(large_tzst, "large_tzst")
s3b_ark = run_extract_ark(large_tzst, "large_tzst")

s4_native = measure_ms(lambda: run_internal_ms([bench_bin, "preview-native", small_5k, "50"]))
s4_7z = measure_ms(lambda: run_internal_ms([bench_bin, "preview-7z", small_5k, "50"]))

s5_native = measure_ms(lambda: run_internal_ms([bench_bin, "list-native", cold_10k_7z]))
s5_7z = measure_ms(lambda: run_timed_cmd([seven_z, "l", "-slt", "--", cold_10k_7z]))

s6a_native = measure_ms(lambda: run_internal_ms([bench_bin, "preview-native", nonsolid_7z, "25"]))
s6a_7z = measure_ms(lambda: run_internal_ms([bench_bin, "preview-7z", nonsolid_7z, "25"]))

s6b_native = measure_ms(lambda: run_internal_ms([bench_bin, "preview-native", solid_7z, "5"]))
s6b_7z = measure_ms(lambda: run_internal_ms([bench_bin, "preview-7z", solid_7z, "5"]))

s7a_native = run_extract_7z_native(solid_7z, "solid_7z")
s7a_7z = run_extract_7z_zip(solid_7z, "solid_7z")

s7b_native = run_extract_7z_native(nonsolid_7z, "nonsolid_7z")
s7b_7z = run_extract_7z_zip(nonsolid_7z, "nonsolid_7z")

s8a_native = measure_ms(lambda: run_internal_ms([bench_bin, "list-native", disc_iso]))
s8a_7z = measure_ms(lambda: run_timed_cmd([seven_z, "l", "-slt", "--", disc_iso]))

s8b_native = run_extract_native(disc_iso, "disc_iso")
s8b_7z = run_extract_7z_zip(disc_iso, "disc_iso")

s8c_native = measure_ms(lambda: run_internal_ms([bench_bin, "preview-native", disc_iso, "25"]))
s8c_7z = measure_ms(lambda: run_internal_ms([bench_bin, "preview-7z", disc_iso, "25"]))

s9a_native = measure_ms(lambda: run_internal_ms([bench_bin, "list-native", pkg_deb]))
s9a_7z = run_list_7z_deb(pkg_deb)

s9b_native = run_extract_native(pkg_deb, "pkg_deb")
s9b_7z = run_extract_7z_deb(pkg_deb, "pkg_deb")

s9c_native = measure_ms(lambda: run_internal_ms([bench_bin, "preview-native", pkg_deb, "10"]))
s9c_7z = measure_ms(lambda: run_internal_ms([bench_bin, "preview-7z-deb", pkg_deb, "10"]))

s10a_native = measure_ms(lambda: run_internal_ms([bench_bin, "list-native", solid_cab]))
s10a_7z = measure_ms(lambda: run_timed_cmd([seven_z, "l", "-slt", "--", solid_cab]))

s10b_native = run_extract_native(native_cab, "native_cab")
s10b_7z = run_extract_7z_zip(native_cab, "native_cab")

s10c_native = run_extract_native(solid_cab, "solid_cab")
s10c_7z = run_extract_7z_zip(solid_cab, "solid_cab")

rust_ver = cmd_out(["rustc", "+stable", "--version"]) if "+stable" in cargo_cmd else cmd_out(["rustc", "--version"])
seven_lines = [l.strip() for l in cmd_out([seven_z, "i"]).splitlines() if l.strip()]
seven_ver = seven_lines[0] if seven_lines else "N/A"
ark_ver = cmd_out([ark_bin, "--version"]) if ark_bin else "N/A"

def fmt(stat):
    if stat is None:
        return "N/A"
    return f"**{stat['median']:.1f} ms** (min {stat['min']:.1f} / max {stat['max']:.1f})"

def speedup(base, nat):
    if base is None or nat is None or nat["median"] <= 0:
        return "N/A"
    return f"**{base['median'] / nat['median']:.2f}x**"

print("# Benchmark Results (MithrilZip Hybrid Engine 0.11.4)")
print()
print("## Environment")
print(f"- **OS:** {os_pretty()}")
print(f"- **Kernel:** {platform.release()}")
print(f"- **CPU:** {cpu_model()} ({os.cpu_count()} logical threads)")
print(f"- **RAM:** {ram_gib()}")
print(f"- **Rust:** {rust_ver}")
print(f"- **7-Zip:** {seven_ver.strip()}")
print(f"- **Ark:** {ark_ver}")
print(f"- **Methodology:** 1 warmup + {runs} timed runs per engine, deterministic synthetic corpus in `{bench_dir}`, `--release` build.")
print()
print("## Results")
print()
print("| Scenario | MithrilZip Native | 7zz | Ark (`ark -b`) | Speedup vs 7zz | Speedup vs Ark |")
print("| --- | --- | --- | --- | --- | --- |")
print(f"| **1. Cold listing** (10,000 files, `.zip`, {os.path.getsize(cold_10k)/1048576:.1f} MiB) | {fmt(s1_native)} | {fmt(s1_7z)} | N/A | {speedup(s1_7z, s1_native)} | N/A |")
print(f"| **2. Small-file extract** (5,000 files, ~100 MiB `.zip`, {os.path.getsize(small_5k)/1048576:.1f} MiB packed) | {fmt(s2_native)} | {fmt(s2_7z)} | {fmt(s2_ark)} | {speedup(s2_7z, s2_native)} | {speedup(s2_ark, s2_native)} |")
print(f"| **3A. Large extract `.zip`** (16 files, 256 MiB raw, {os.path.getsize(large_zip)/1048576:.1f} MiB packed) | {fmt(s3a_native)} | {fmt(s3a_7z)} | {fmt(s3a_ark)} | {speedup(s3a_7z, s3a_native)} | {speedup(s3a_ark, s3a_native)} |")
print(f"| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, {os.path.getsize(large_tzst)/1048576:.1f} MiB packed) | {fmt(s3b_native)} | {fmt(s3b_7z)} | {fmt(s3b_ark)} | {speedup(s3b_7z, s3b_native)} | {speedup(s3b_ark, s3b_native)} |")
print(f"| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | {fmt(s4_native)} | {fmt(s4_7z)} | N/A | {speedup(s4_7z, s4_native)} | N/A |")
print(f"| **5. Cold listing `.7z`** (10,000 files, solid LZMA2, {os.path.getsize(cold_10k_7z)/1048576:.1f} MiB) | {fmt(s5_native)} | {fmt(s5_7z)} | N/A | {speedup(s5_7z, s5_native)} | N/A |")
print(f"| **6A. Quick Preview `.7z` (non-solid)** (25 reads, 500-entry LZMA2, {os.path.getsize(nonsolid_7z)/1048576:.1f} MiB) | {fmt(s6a_native)} | {fmt(s6a_7z)} | N/A | {speedup(s6a_7z, s6a_native)} | N/A |")
print(f"| **6B. Quick Preview `.7z` (solid)** (5 reads, 1,000-entry solid LZMA2, {os.path.getsize(solid_7z)/1048576:.1f} MiB) | {fmt(s6b_native)} | {fmt(s6b_7z)} | N/A | {speedup(s6b_7z, s6b_native)} | N/A |")
print(f"| **7A. Solid extract `.7z`** (1,000 files, 64 MiB raw solid LZMA2, {os.path.getsize(solid_7z)/1048576:.1f} MiB packed) | {fmt(s7a_native)} | {fmt(s7a_7z)} | N/A | {speedup(s7a_7z, s7a_native)} | N/A |")
print(f"| **7B. Non-solid extract `.7z`** (500 files, 16 MiB raw LZMA2, {os.path.getsize(nonsolid_7z)/1048576:.1f} MiB packed) | {fmt(s7b_native)} | {fmt(s7b_7z)} | N/A | {speedup(s7b_7z, s7b_native)} | N/A |")
print(f"| **8A. Cold listing `.iso`** (500 files, ISO 9660/Joliet/RR, {os.path.getsize(disc_iso)/1048576:.1f} MiB) | {fmt(s8a_native)} | {fmt(s8a_7z)} | N/A | {speedup(s8a_7z, s8a_native)} | N/A |")
print(f"| **8B. Extract `.iso`** (500 files, 32 MiB ISO 9660, {os.path.getsize(disc_iso)/1048576:.1f} MiB) | {fmt(s8b_native)} | {fmt(s8b_7z)} | N/A | {speedup(s8b_7z, s8b_native)} | N/A |")
print(f"| **8C. Quick Preview `.iso`** (25 seek reads, 32 MiB ISO 9660) | {fmt(s8c_native)} | {fmt(s8c_7z)} | N/A | {speedup(s8c_7z, s8c_native)} | N/A |")
print(f"| **9A. Cold listing `.deb`** (250 files inside `data.tar.gz`, {os.path.getsize(pkg_deb)/1048576:.1f} MiB packed) | {fmt(s9a_native)} | {fmt(s9a_7z)} | N/A | {speedup(s9a_7z, s9a_native)} | N/A |")
print(f"| **9B. Extract `.deb`** (250 files, 16 MiB raw `data.tar.gz`, {os.path.getsize(pkg_deb)/1048576:.1f} MiB packed) | {fmt(s9b_native)} | {fmt(s9b_7z)} | N/A | {speedup(s9b_7z, s9b_native)} | N/A |")
print(f"| **9C. Quick Preview `.deb`** (10 reads inside 16 MiB `data.tar.gz`) | {fmt(s9c_native)} | {fmt(s9c_7z)} | N/A | {speedup(s9c_7z, s9c_native)} | N/A |")
print(f"| **10A. Cold listing `.cab`** (64 files, solid MSZIP, {os.path.getsize(solid_cab)/1048576:.1f} MiB) | {fmt(s10a_native)} | {fmt(s10a_7z)} | N/A | {speedup(s10a_7z, s10a_native)} | N/A |")
print(f"| **10B. Extract `.cab` (8 files, solid MSZIP, 7zz fallback)** (8 files, 8 MiB raw MSZIP, {os.path.getsize(native_cab)/1048576:.1f} MiB packed) | {fmt(s10b_native)} | {fmt(s10b_7z)} | N/A | {speedup(s10b_7z, s10b_native)} | N/A |")
print(f"| **10C. Extract `.cab` (64 files, solid MSZIP, 7zz fallback)** (64 files, 8 MiB raw solid MSZIP, {os.path.getsize(solid_cab)/1048576:.1f} MiB packed) | {fmt(s10c_native)} | {fmt(s10c_7z)} | N/A | {speedup(s10c_7z, s10c_native)} | N/A |")
PY
