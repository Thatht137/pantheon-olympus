"""在独立临时目录测量一万份虚构材料。"""
import argparse
import json
import os
import platform
import subprocess
import tempfile
import time
from pathlib import Path


def measure(exe, base):
    env = dict(os.environ, OLYMPUS_HOME=str(base / "workspaces"))

    def run(*args):
        start = time.perf_counter()
        proc = subprocess.run(
            [exe, "--json", "--workspace", "bench", *args],
            cwd=base, env=env, capture_output=True, check=True,
            stdin=subprocess.DEVNULL, timeout=900,
        )
        elapsed = time.perf_counter() - start
        return json.loads(proc.stdout), round(elapsed, 4)

    root = base / "合成档案"
    for i in range(100):
        folder = root / f"分组{i:02}"
        folder.mkdir(parents=True)
        for j in range(100):
            n = i * 100 + j
            (folder / f"{n:05}.txt").write_text(
                f"合成实验 {n}  读数 A{n:05} " + ("示波器" if n == 5731 else "光源"),
                encoding="utf8",
            )
    run("init")
    _, preview = run("register", str(root))
    first, initial = run("scan")
    second, incremental = run("scan")
    results, query = run("search", "示波器 type:file")
    indexed, inventory = run("inventory", "add", str(root))
    names, lookup = run("inventory", "find", "分组57 05731")
    assert indexed["files"] == 10000 and indexed["errors"] == 0
    assert names["total"] == 1 and names["rows"][0]["title"] == "05731.txt"
    assert first["processed"] == 10000 and first["errors"] == 0, first
    assert second["unchanged"] == 10000 and second["errors"] == 0, second
    assert len(results) == 1 and results[0]["title"] == "05731.txt"
    print(json.dumps(dict(
        os=platform.system(), release=platform.release(), arch=platform.machine(),
        cpu_threads=os.cpu_count(), files=10000, preview_s=preview, initial_s=initial,
        incremental_s=incremental, query_s=query, hits=len(results),
        inventory_s=inventory, lookup_s=lookup,
    ), ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="olympus-bench-") as tmp:
        measure(args.executable.resolve(strict=True), Path(tmp))

