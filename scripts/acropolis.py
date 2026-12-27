"""使用真实终端、工作区和临时原件验证恢复流程。"""
import argparse
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import tempfile
from pathlib import Path
from terminal import terminal


def verify(binary, root):
    env = dict(os.environ, OLYMPUS_HOME=str(root / "spaces"), TERM="xterm-256color")
    project = root / "Echo Board"
    project.mkdir()
    for n in range(1, 5):
        (project / f"0{n}.txt").write_text(f"合成步骤 {n}", encoding="utf8")

    def hashes():
        return {f.name: hashlib.sha256(f.read_bytes()).hexdigest() for f in project.iterdir()}

    args = [binary, "--workspace", "bench", "--lang", "en"]

    def run(*cmd):
        p = subprocess.run([*args, "--json", *cmd], env=env, capture_output=True, check=True)
        return json.loads(p.stdout)

    before = hashes()
    run("init")
    record = run("register", str(project))
    assert run("scan")["processed"] == 4
    intro = b"OLYMPUS"
    note = "双峰会不会来自采样？".encode()
    step = "先测空载噪声".encode()
    esc = b"\x1b"
    down = b"\x1b[B"
    terminal(env, args, [
        (intro, b"\r"), (b"03.txt", down * 10), (b"", b"\x0e"),
        (b"Quick note", note + b"\r"), (b"Note saved", b"."),
        (b"Next step", step + b"\r"), (b"Saved", b"?"),
        (b"Help", esc), (b"", b"\x1bOS"), (b"", esc), (b"", b"q"),
    ], 136)
    with sqlite3.connect((root / "spaces/bench/olympus.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        obj, anchor = db.execute("SELECT object_id,anchor FROM work_context ORDER BY touched DESC LIMIT 1").fetchone()
        assert obj == record["id"] and Path(anchor).name == "03.txt"
        assert db.execute("SELECT anchor FROM captures").fetchone()[0] == anchor
    for cols in (80,112,136,144,180):
        output = terminal(env, args, [
            (intro, b"\r"), (b"03.txt", b"\x0b"), (b"Search workspace", "双峰\r".encode()),
            (b"SEARCH", b"\r"), (b"TAIL", esc), (b"", esc), (b"03.txt", b"\r"), (b"", b"q"),
        ], cols)
        screen = re.sub(rb"\033\[[0-9;?]*[A-Za-z]", b"", output)
        assert step in screen and note in screen, (cols, step in screen, note in screen, screen[:320])
    assert run("search", "双峰")[0]["kind"] == "idea"
    assert before == hashes()
    print("PASS: PTY Ctrl+N / Ctrl+K, third file, source, steps, restart, five widths, Esc, originals")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    with tempfile.TemporaryDirectory(prefix="olympus-terminal-") as tmp:
        verify(str(parser.parse_args().binary.resolve(strict=True)), Path(tmp))
