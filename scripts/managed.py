"""在合成项目和伪终端中验证任务权限。"""
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path
from terminal import terminal


def verify(binary, lab):
    env = dict(os.environ, OLYMPUS_HOME=str(lab / "spaces"), TERM="xterm-256color")
    project = lab / "Echo Lab"
    project.mkdir()
    (project / "board.txt").write_text("复测步骤", "utf8")
    task = lab / "job.py"
    task.write_text("""from pathlib import Path
import sys
assert Path.cwd() == Path(__file__).parent / 'Echo Lab'
Path(__file__).with_suffix('.started').write_text('done')
print('password=synthetic-private')
print('READY123')
sys.stdin.readline()
""", "utf8")
    args = [binary, "--workspace", "bench", "--lang", "en"]
    for cmd in (["init"], ["register", str(project)], ["scan"]):
        subprocess.run([*args, "--json", *cmd], env=env, check=True, capture_output=True)
    down, right, home = b"\x1b[B", b"\x1b[C", b"\x1b[H"
    job = json.dumps(["-I", "-u", "-B", str(task)]).encode()
    program = str(Path(sys.executable).resolve(strict=True)).encode()
    start = [(b"OLYMPUS", b"\r"), (b"PROJECTS", home + right * 4 + b"\r")]
    terminal(env, args, [
        *start, (b"", b"\r\r"), (b"Task name", b"Measurement\r\r"),
        (b"", program + b"\r\r"), (b"Arguments", job + b"\r"),
        (b"", down * 3 + b"\r"), (b"", right + b"\r"),
        (b"", b"\r\r"), (b"", b"\r"), (b"", b"q"),
    ], 136)
    uri = (lab / "spaces/bench/olympus.sqlite").as_uri() + "?mode=ro"
    with sqlite3.connect(uri, uri=True) as db:
        assert db.execute("SELECT count(*) FROM task_definitions").fetchone()[0] == 1
        assert db.execute("SELECT count(*) FROM task_runs").fetchone()[0] == 0
    assert not task.with_suffix(".started").exists()

    transcript = terminal(env, args, [
        *start, (b"", b"\r\r"), (b"", right + b"\r"), (b"READY123", b" "),
        (b"Paused", b"\x1b"), (b"PROJECTS", b"q"), (b"", b"\r"),
        (b"", b"q"), (b"", right + b"\r"),
    ], 136)
    assert b"synthetic-private" not in transcript
    assert task.with_suffix(".started").read_text() == "done"
    with sqlite3.connect(uri, uri=True) as db:
        assert db.execute("SELECT state FROM task_runs").fetchall() == [("stopped",)]
        assert db.execute("SELECT status FROM records WHERE kind='project'").fetchone()[0] == "active"
    assert (project / "board.txt").read_text("utf8") == "复测步骤"
    print("PASS: PTY task approval / launch / redaction / pause / return / stop on quit")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="olympus-job-") as tmp:
        verify(str(Path(sys.argv[1]).resolve(strict=True)), Path(tmp))
