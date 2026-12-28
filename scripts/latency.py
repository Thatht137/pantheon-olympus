"""在隔离目录用实际程序测量终端响应。"""
import argparse
import json
import math
import os
import platform
import sqlite3
import subprocess
import tempfile
import threading
import time
from pathlib import Path

QUERIES = ["A25", "示波器", "type:award year:2025", "国奖 2025",
           "R-00583", "001.bmp", "混合 Echo 00037", "信号+Δ", "WAVE_reference_73331", "长路径 24680"]


def profile(data):
    ordered = sorted(data)

    def q(p):
        return round(ordered[math.ceil(p * len(ordered)) - 1], 2)

    return dict(n=len(data), p50_ms=q(.50), p95_ms=q(.95), max_ms=q(1), samples=[round(n, 2) for n in data])


class Workload:
    def __init__(self, exe, folder):
        self.exe = str(exe)
        self.folder = Path(folder)
        self.env = dict(os.environ, OLYMPUS_HOME=str(self.folder / "workspaces"), TERM="xterm-256color")
        for key in ("NO_COLOR", "OLYMPUS_SEARCH_KEY", "OLYMPUS_NOTE_KEY"):
            self.env.pop(key, None)
        self.args = [self.exe, "--workspace", "bench", "--lang", "en"]
        self.calls = []
        self.stop = threading.Event()
        self.failure = None
        self.result = dict(os=platform.platform(), arch=platform.machine(), cpu_threads=os.cpu_count())
        self.path = self.folder / "workspaces/bench/olympus.sqlite"

    def cli(self, *args):
        options = {"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}
        run = subprocess.run([*self.args, "--json", *args], cwd=self.folder, env=self.env,
                             capture_output=True, stdin=subprocess.DEVNULL, check=True, timeout=120, **options)
        return json.loads(run.stdout)

    def seed(self):
        self.cli("init")
        root = self.folder / "Bench-00"
        root.mkdir()
        for i in range(1200):
            (root / f"signal-{i:04}.txt").write_text("同一合成文档", encoding="utf8")
        first = self.cli("register", str(root))["id"]
        assert self.cli("scan")["processed"] == 1200
        db = sqlite3.connect(self.path)
        with db:
            db.execute("UPDATE records SET number=0 WHERE id=?", (first,))
            db.execute("UPDATE events SET date_value='2025-02-02',precision='day' WHERE record_id=?", (first,))
            db.executemany("INSERT INTO records(id,kind,title,number) VALUES(?,'project',?,?)",
                           [(f"proj{n}", f"Bench-{n:02}", n) for n in range(1, 60)])
            rows = []
            for i in range(10000-db.execute("SELECT count(*) FROM records").fetchone()[0]):
                kind = "award" if i < 300 else ("study" if i < 600 else "idea")
                title = f"混合 Echo R-{i:05} 合成材料"
                summary = "原始示波器信号+Δ" if i == 37 else f"试验记录 {i}"
                rows.append((f"mat{i}", kind, title, summary))
            db.executemany("INSERT INTO records(id,kind,title,summary) VALUES(?,?,?,?)", rows)
            db.execute("INSERT INTO aliases VALUES('mat37','A25')")
            db.executescript("""
                INSERT INTO evidence(id,record_id,field,value,review_state,locator)
                    VALUES('prize','mat37','level','国家级','verified','公示第 3 行');
                INSERT INTO events(id,record_id,kind,date_value,precision)
                    SELECT 'evt'||id,id,kind,'2025-02-02','day' FROM records WHERE id LIKE 'mat%' OR id LIKE 'proj%';
                INSERT INTO inventory_sources(path,files,revision) VALUES('synthetic',98800,1);
            """)
            batches = [(i+1, str(self.folder / "Collection" / ("合成目录-"*7) / f"长路径{i:04}")) for i in range(988)]
            db.executemany("INSERT INTO inventory_directories(id,source_id,path) VALUES(?,1,?)", batches)

            def names():
                for i in range(98800):
                    title = "001.bmp" if i == 456 else f"WAVE_reference_{i:05}.txt"
                    yield (i//100+1,title,i+1,1720000000000000000+i)

            db.executemany("INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(?,?,?,?)", names())
            r = db.execute("SELECT count(*) FROM records").fetchone()[0]
            n = db.execute("SELECT count(*) FROM inventory_items").fetchone()[0]
            f = db.execute("SELECT count(*) FROM locations").fetchone()[0]
            assert r == 10000 and n + f == 100000
        db.close()
        assert self.cli("doctor")["integrity"] == "ok"
        self.result.update(records=r, paths=n+f, physical_paths=f, metadata_paths=n, bytes=self.path.stat().st_size)

    def start_scan(self):
        self.stop.clear()

        def worker():
            try:
                while not self.stop.is_set():
                    start = time.perf_counter()
                    report = self.cli("scan")
                    assert report["processed"] == 1200 and report["errors"] == 0
                    self.calls.append((time.perf_counter()-start)*1000)
            except Exception as e:
                self.failure = e

        self.thread = threading.Thread(target=worker)
        self.thread.start()
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline and not self.failure:
            db = sqlite3.connect(self.path.as_uri() + "?mode=ro", uri=True)
            try:
                if db.execute("SELECT state FROM roots").fetchone()[0] == "scanning":
                    return
            finally:
                db.close()
            time.sleep(.005)
        self.stop_scan()
        raise RuntimeError("scanner did not enter the requested state")

    def stop_scan(self):
        self.stop.set()
        self.thread.join(125)
        assert not self.thread.is_alive()
        if self.failure:
            raise self.failure
        self.result["scans"] = profile(self.calls)


class Terminal:
    def __init__(self, workload):
        import fcntl
        import pty
        import struct
        import termios

        self.pty, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 31, 136, 0, 0))
        start = time.perf_counter()
        self.proc = subprocess.Popen(workload.args, cwd=workload.folder, env=workload.env, stdin=slave,
                                     stdout=slave, stderr=slave, start_new_session=True)
        os.close(slave)
        try:
            self.receive(b"OVERVIEW")
            self.go(b"\x1b[B")
            self.startup = (time.perf_counter() - start) * 1000
        except BaseException:
            self.proc.kill()
            self.proc.wait()
            os.close(self.pty)
            raise

    def receive(self, match=b"", edit=False):
        import select

        buf = bytearray()
        deadline = time.monotonic() + 12
        cursor = b"\x1b[?25h" if edit else b"\x1b[?25l"
        while time.monotonic() < deadline:
            if select.select([self.pty], [], [], .02)[0]:
                buf.extend(os.read(self.pty, 65536))
                if match in buf and cursor in buf[buf.find(match):]:
                    return bytes(buf)
        raise AssertionError((match, buf[:350], buf[-220:]))

    def go(self, keys, match=b"", edit=False):
        import select

        while select.select([self.pty], [], [], 0)[0]:
            os.read(self.pty, 65536)
        start = time.perf_counter()
        os.write(self.pty, keys)
        data = self.receive(match, edit)
        return (time.perf_counter() - start) * 1000, data

    def move(self, i):
        dt, _ = self.go(b"\x1b[A" if i % 2 == 0 else b"\x1b[B")
        return dt

    def look(self, text):
        self.go(b"/", b"Search workspace", True)
        os.write(self.pty, text.encode())
        time.sleep(.07)
        dt, buf = self.go(b"\r", b"SEA")
        assert b"No matches" not in buf, text
        self.go(b"\x1b", b"OVE")
        return dt

    def lens(self):
        self.go(b"\x1bOQ", b"View", True)
        dt, _ = self.go(b"\r", b"LIB")
        self.go(b"\x1b", b"OVE")
        return dt

    def close(self):
        try:
            os.write(self.pty, b"q")
            assert self.proc.wait(timeout=10) == 0
        finally:
            if self.proc.poll() is None:
                self.proc.kill()
                self.proc.wait()
            os.close(self.pty)

    def sample(self):
        stats = Path(f"/proc/{self.proc.pid}/stat").read_text().split()
        cpu = (int(stats[13]) + int(stats[14])) / os.sysconf("SC_CLK_TCK")
        return time.monotonic(), cpu, int(stats[23]) * os.sysconf("SC_PAGESIZE") / 1048576


def idle(app):
    t0, c0, _ = app.sample()
    values = []
    for _ in range(10):
        time.sleep(1)
        t, cpu, rss = app.sample()
        values.append({"s": round(t-t0, 2), "cpu_single_core_pct": round((cpu-c0)*100/(t-t0), 3),
                       "rss_MiB": round(rss, 2)})
    return values


def benchmark(w, n, client):
    w.seed()
    cold = client(w)
    w.result["first_start_ms"] = round(cold.startup, 2)
    cold.close()
    for mode in ["warm", "scan"]:
        if mode == "scan":
            w.start_scan()
        try:
            starts, creation = [], []
            for _ in range(n):
                app = client(w)
                starts.append(app.startup)
                if hasattr(app, "creation"):
                    creation.append(app.creation)
                app.close()
            app = client(w)
            try:
                if hasattr(app, "train"):
                    app.train()
                moves = [app.move(i) for i in range(n*2)]
                queries = [app.look(QUERIES[i % len(QUERIES)]) for i in range(n)]
                views = [app.lens() for _ in range(n)]
                if mode == "warm":
                    w.result["idle"] = idle(app)
                w.result[mode] = dict(startup=profile(starts), selection=profile(moves),
                                      search=profile(queries), lens=profile(views))
                if creation:
                    w.result[mode]["create_process"] = profile(creation)
            finally:
                app.close()
        finally:
            if mode == "scan":
                w.stop_scan()
    print(json.dumps(w.result))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    if args.samples < 1 or platform.system() not in ("Windows", "Linux"):
        parser.error("Use a positive sample count on Windows or Linux")
    runner = Terminal
    if os.name == "nt":
        from latency_win import Client
        runner = Client
    with tempfile.TemporaryDirectory(prefix="olympus-latency-") as tmp:
        benchmark(Workload(args.executable.resolve(strict=True), Path(tmp)), args.samples, runner)
