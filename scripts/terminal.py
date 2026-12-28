"""在 Linux 伪终端用合成数据验证按键、确认和终端恢复。"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time


def terminal(env, args, steps, cols=128, expected=0):
    master, slave = pty.openpty()
    original = termios.tcgetattr(slave)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, cols, 0, 0))
    def attach():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    proc = subprocess.Popen(args, stdin=slave, stdout=slave, stderr=slave, env=env, preexec_fn=attach)
    data = bytearray()
    transcript = bytearray()

    def drain(duration):
        until = time.monotonic() + duration
        while (remaining := until - time.monotonic()) > 0:
            if not select.select([master], [], [], remaining)[0]:
                break
            data.extend(os.read(master, 65536))

    try:
        for needle, keys in steps:
            until = time.monotonic() + 15
            while needle not in data and time.monotonic() < until and proc.poll() is None:
                drain(0.05)
            if needle not in data:
                raise AssertionError(f"missing {needle!r} in terminal output {bytes(data[-400:])!r}")
            transcript.extend(data)
            data.clear()
            os.write(master, keys)
            drain(0.16)
        until = time.monotonic() + 10
        while proc.poll() is None and time.monotonic() < until:
            drain(0.05)
        assert proc.poll() == expected, (proc.poll(), bytes(data[-400:]))
        assert termios.tcgetattr(slave) == original
        if "--demo" in args or len(args) == 1 or "about" in args:
            assert b"\x1b[?1049l" in data
        transcript.extend(data)
        return bytes(transcript)
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
        os.close(master)
        os.close(slave)


def verify(exe, base):
    env = dict(os.environ, OLYMPUS_HOME=str(base / "workspaces"), TERM="xterm-256color")
    main = [exe, "--demo", "--classic", "--lang", "en"]
    colors = dict(env, COLORTERM="truecolor")
    colors.pop("NO_COLOR", None)
    terminal(colors, [*main, "--theme", "vellum"], [
        (b"48;2;246;239;220", b"\x1bOR"),
        (b"48;2;244;248;253", b"q"),
    ])
    terminal(colors, [exe,"--classic"], [
        (b"OLYMPUS", b"\x1bOR"), (b"48;2;246;239;220", b"1"),
        (b"demo", b"q"),
    ])
    terminal(env, main, [
        (b"demo", b"\x1bOS"), (b"CPU", b"2"), (b"main", b"3"),
        (b"", b"4"), (b"", b"/"), (b"", "示波器\r".encode()),
        (b"", b"o"), (b"", b"\x1b"), (b"", b"5"), (b"2026", b"]"),
        (b"", b"6"), (b"example.org", b"\x1bOS"), (b"", b"q"),
    ], cols=132)
    terminal(env, main, [(b"demo", b"/"), (b"", b"q"), (b"q", b"Q"), (b"Q", b"\x1b"), (b"", b"Q")])
    terminal(env, [exe], [(b"OLYMPUS", b"Q")])
    terminal(env, main, [
        (b"demo", b"\x1b[15~"), (b"001.bmp", b"/"),
        (b"", b"001\r"), (b"", b"\r"), (b"demo/", b"\x1b"),
        (b"", b"\x1b"), (b"", b"\x1b[15~"), (b"", b"Q"),
    ], cols=132)
    for cols in (69, 88, 129):
        terminal(env, main, [(b"demo", b"/"), (b"", b"SB25\r"), (b"", b"\x1bOQ"),
                             (b"", b"\r"), (b"", b"\x1b"), (b"", b"q")], cols)
    terminal(env, [exe,"--classic"], [(b"OLYMPUS", b"1"), (b"demo", b"\x03")])
    terminal(env, [exe, "about", "--fun"], [(b"Programmer", b"\x1b[C"), (b"Probably", b"q")])
    work = [exe, "--classic", "--workspace", "scratch"]
    source, target = base / "root" / "001.txt", base / "root" / "002.txt"
    source.parent.mkdir()
    source.write_text("synthetic", encoding="utf8")

    def call(*args):
        result = subprocess.run([*work, "--json", *args], env=env, check=True, capture_output=True)
        return json.loads(result.stdout)

    call("init")
    assert call("inventory", "add", str(source.parent))["files"] == 1
    terminal(env, [*work, "--lang", "en"], [
        (b"scratch", b"\x1b[15~"), (b"001.txt", b"/"), (b"", b"qQ\r"), (b"matches", b"\x1b"),
        (b"001.txt", b"Q"),
    ])
    ident = str(call("inventory", "sources")[0]["id"])
    forget = [*work, "inventory", "forget", ident]
    terminal(env, forget, [(b"YES", b"\r")], expected=6)
    assert call("inventory", "stats")["files"] == 1
    terminal(env, forget, [(b"YES", b"YES\r")])
    assert call("inventory", "stats")["files"] == 0 and source.is_file()
    call("register", str(source.parent))
    call("scan")
    move = [*work, "move", str(source), str(target)]
    terminal(env, move, [(b"YES", b"\r")], expected=6)
    assert source.is_file() and not target.exists()
    terminal(env, move, [(b"YES", b"YES\r")])
    assert target.is_file() and not source.exists()
    operation = call("operations")[0]
    assert operation["state"] == "done"
    terminal(env, [*work, "undo", operation["id"]], [(b"YES", b"YES\r")])
    assert not target.exists() and source.read_text(encoding="utf8") == "synthetic"
    for i in range(10000):
        (source.parent / f"test-{i}.txt").write_text(f"sample-{i}",encoding="utf8")
    terminal(env, [*work, "--lang", "en"], [
        (b"scratch", b"s"),
        (b"Start read-only scan", b"\x1b[C\r"),
        (b"Indexing", b"\t/synthetic\rx"),
        (b"Cancel", b"q"),
    ])
    assert call("roots")[0]["state"] == "cancelled"
    assert call("scan")["processed"] == 10001
    print("PASS: three widths, search, F2, F3, F4, F5, inventory, q/Q, Esc, Ctrl+C, fun, move cancellation, move and undo, live indexing and retry")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="olympus-tty-") as tmp:
        verify(str(opts.binary.resolve(strict=True)), Path(tmp))

