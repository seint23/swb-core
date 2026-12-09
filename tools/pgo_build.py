"""Profile-guided (PGO) build of the Python extension.

    rustup component add llvm-tools-preview
    python -B tools/pgo_build.py [--out python/swb_core.pyd] [--work target/pgo]

1. instrumented build  2. RL, self-play and teacher-search workloads (tools/pgo_workload.py)
3. llvm-profdata merge  4. profile-use build, copied to --out.

Game outputs are identical to a normal release build; only speed changes. Re-run
after changing the engine: a stale profile costs speed, not correctness.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

CORE = Path(__file__).resolve().parents[1]
# (part, seed, merge weight): the batch-environment profiles get 4x weight so the
# long teacher-search run does not dominate the merged profile.
WORKLOADS = [(part, seed, 4) for seed in (9001, 9002) for part in ("rl1", "rl16", "sp")] + [("teach", 9001, 1)]


def rustc(*args: str) -> str:
    # run where cargo runs, so a toolchain override picks the same LLVM
    return subprocess.run(["rustc", *args], cwd=CORE, check=True, capture_output=True, text=True).stdout


def profdata() -> Path:
    host = next(l.split(":", 1)[1].strip() for l in rustc("-vV").splitlines() if l.startswith("host:"))
    exe = "llvm-profdata.exe" if os.name == "nt" else "llvm-profdata"
    p = Path(rustc("--print", "sysroot").strip()) / "lib" / "rustlib" / host / "bin" / exe
    if not p.exists():
        raise SystemExit(f"{p} not found; run: rustup component add llvm-tools-preview")
    return p


def build(target: Path, flag: str) -> Path:
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    if "CARGO_ENCODED_RUSTFLAGS" in env:  # takes precedence over RUSTFLAGS
        env["CARGO_ENCODED_RUSTFLAGS"] = "".join(f for f in (env["CARGO_ENCODED_RUSTFLAGS"], flag) if f)
    else:
        env["RUSTFLAGS"] = (env.get("RUSTFLAGS", "") + " " + flag).strip()
    subprocess.run(["cargo", "build", "--release", "--features", "python"], cwd=CORE, env=env, check=True)
    name = {"nt": "swb_core.dll"}.get(os.name, "libswb_core.dylib" if sys.platform == "darwin" else "libswb_core.so")
    return target / "release" / name


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=CORE / "python" / ("swb_core.pyd" if os.name == "nt" else "swb_core.so"))
    ap.add_argument("--work", type=Path, default=CORE / "target" / "pgo")
    a = ap.parse_args()
    work = a.work.resolve()
    raw = work / "raw"
    shutil.rmtree(raw, ignore_errors=True)
    raw.mkdir(parents=True)
    merge = profdata()

    lib = build(work / "gen", f"-Cprofile-generate={(raw / 'build').as_posix()}")
    mod = work / "gen-module"
    mod.mkdir(exist_ok=True)
    shutil.copy2(lib, mod / ("swb_core.pyd" if os.name == "nt" else "swb_core.so"))

    inputs = []
    for i, (part, seed, weight) in enumerate(WORKLOADS):
        run = raw / f"run{i}"
        env = dict(os.environ, LLVM_PROFILE_FILE=(run / "swb-%p-%m.profraw").as_posix())
        subprocess.run([sys.executable, "-B", str(CORE / "tools" / "pgo_workload.py"), str(mod), part, str(seed)], env=env, check=True)
        profiles = sorted(run.glob("*.profraw"))
        if not profiles:
            raise SystemExit(f"{part} wrote no .profraw; is the build instrumented?")
        inputs += [f"-weighted-input={weight},{f}" for f in profiles]

    merged = work / "merged.profdata"
    subprocess.run([str(merge), "merge", "-o", str(merged), *inputs], check=True)

    lib = build(work / "use", f"-Cprofile-use={merged.as_posix()}")
    a.out.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(lib, a.out)
    print(f"{a.out}  (profile: {merged})")


if __name__ == "__main__":
    main()
