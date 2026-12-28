"""用测试进程自己的窗口判断选中行和页面切换。"""
import ctypes as c
from ctypes import wintypes as t
import subprocess
import time
from time import perf_counter as tick

user = c.WinDLL("user32", use_last_error=True)
gdi = c.WinDLL("gdi32", use_last_error=True)
user.SetProcessDpiAwarenessContext(c.c_void_p(-4))
user.GetDpiForWindow.restype = c.c_uint
user.GetDC.restype = t.HDC
gdi.CreateDIBSection.restype = t.HBITMAP
gdi.CreateCompatibleDC.restype = t.HDC
gdi.SelectObject.restype = t.HGDIOBJ
callback = c.WINFUNCTYPE(t.BOOL, t.HWND, t.LPARAM)


class Counters(c.Structure):
    _fields_ = [("cb", t.DWORD), ("pf", t.DWORD), ("peak", c.c_size_t),
                ("rss", c.c_size_t), ("rest", c.c_size_t * 6)]


class Client:
    def __init__(self, workload):
        si = subprocess.STARTUPINFO()
        si.dwFlags = subprocess.STARTF_USESHOWWINDOW
        si.wShowWindow = subprocess.SW_HIDE
        start = tick()
        self.proc = subprocess.Popen([*workload.args, "--window"], cwd=workload.folder, env=workload.env,
                                     startupinfo=si, creationflags=subprocess.CREATE_NO_WINDOW)
        self.creation = (tick() - start) * 1000
        self.h = self.mem = self.bmp = self.original = None
        try:
            self.attach()
            self.key(40)
            self.selected(11)
            self.startup = (tick() - start) * 1000
            self.home = self.read(13, 0)
        except BaseException:
            self.release()
            raise

    def attach(self):
        @callback
        def own(hwnd, _):
            pid = t.DWORD()
            user.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if pid.value == self.proc.pid:
                name = c.create_unicode_buffer(100)
                user.GetClassNameW(hwnd, name, len(name))
                if name.value == "Pantheon.Olympus":
                    self.h = t.HWND(hwnd)
                    return False
            return True

        deadline = tick() + 15
        while not self.h:
            user.EnumWindows(own, 0)
            if not self.h:
                assert self.proc.poll() is None and tick() < deadline
                time.sleep(.001)
        assert user.SetWindowPos(self.h, 0, -25800, -24100, 0, 0, 0x15)
        user.ShowWindow(self.h, 4)
        r = t.RECT()
        while True:
            dpi = user.GetDpiForWindow(self.h)
            if dpi and user.GetClientRect(self.h, c.byref(r)) and r.right:
                break
            assert self.proc.poll() is None and tick() < deadline
            time.sleep(.003)
        self.cw = (dpi * 11 + 48) // 96
        self.ch = (self.cw * 25 + 5) // 11
        self.width = r.right
        self.x = (r.right - 136*self.cw) // 2
        self.y = (r.bottom - 31*self.ch) // 2
        assert self.x == self.cw and self.y == self.cw//2, "Use a 136x31 display area"
        src = t.HDC(user.GetDC(self.h))
        try:
            self.mem = t.HDC(gdi.CreateCompatibleDC(src))
            self.ptr = c.c_void_p()
            hdr = (c.c_int32 * 10)(40, r.right, -r.bottom, (32 << 16) | 1, 0, 0, 0, 0, 0, 0)
            self.bmp = gdi.CreateDIBSection(src, c.byref(hdr), 0, c.byref(self.ptr), 0, 0)
            assert self.bmp and self.mem and self.ptr.value
            self.original = t.HGDIOBJ(gdi.SelectObject(self.mem, t.HBITMAP(self.bmp)))
        finally:
            user.ReleaseDC(self.h, src)

    def owned(self):
        pid = t.DWORD()
        assert self.proc.poll() is None
        assert user.GetWindowThreadProcessId(self.h, c.byref(pid)) and pid.value == self.proc.pid

    def key(self, code):
        self.owned()
        assert user.PostMessageW(self.h, 0x100, code, 1)
        user.PostMessageW(self.h, 0x101, code, 0xc0000001)

    def read(self, x, y, point=False):
        dx = x*self.cw + self.x
        dy = y*self.ch + self.y + (0 if point else self.ch//2)
        self.owned()
        assert user.PrintWindow(self.h, self.mem, 3)
        gdi.GdiFlush()
        size = 3 if point else 4*17*self.cw
        return c.string_at(self.ptr.value + 4*(self.width*dy + dx), size)

    def until(self, fn):
        deadline = tick() + 10
        while tick() < deadline:
            if fn():
                return
            time.sleep(.001)
        raise AssertionError("Native window did not reach the expected page")

    def selected(self, row):
        self.until(lambda: self.read(90, row, True) == bytes([78, 62, 33]))

    def move(self, i):
        start = tick()
        self.key(40 if i % 2 else 38)
        self.selected(11 if i % 2 else 10)
        return 1000*(tick() - start)

    def dialog(self, key, x, y):
        self.key(key)
        self.until(lambda: self.read(x, y, True) == bytes([0x62, 0xaa, 0xd4]))

    def look(self, text):
        self.dialog(0xbf, 28, 12)
        self.owned()
        for char in text:
            assert user.PostMessageW(self.h, 0x102, ord(char), 1)
        time.sleep(.15)
        return self.enter(self.search)

    def lens(self):
        self.dialog(0x71, 31, 11)
        return self.enter(self.library)

    def enter(self, target):
        start = tick()
        self.key(13)
        self.until(lambda: self.read(13, 0) == target)
        elapsed = 1000*(tick() - start)
        self.key(27)
        self.until(lambda: self.read(13, 0) == self.home)
        return elapsed

    def train(self):
        # 从实际界面取标题像素，区分输入框、查找中和结果页。
        self.dialog(0xbf, 28, 12)
        for char in "A25":
            assert user.PostMessageW(self.h, 0x102, ord(char), 1)
        self.key(13)
        time.sleep(1.6)
        self.search = self.read(13, 0)
        self.key(27)
        self.until(lambda: self.read(13, 0) == self.home)
        self.dialog(0x71, 31, 11)
        self.key(13)
        time.sleep(1.6)
        self.library = self.read(13, 0)
        assert len({self.home, self.search, self.library}) == 3
        self.key(27)
        self.until(lambda: self.read(13, 0) == self.home)

    def sample(self):
        handle = t.HANDLE(int(self.proc._handle))
        arr = (c.c_ulonglong * 4)()
        assert c.windll.kernel32.GetProcessTimes(handle, *[c.byref(arr, 8*k) for k in range(4)])
        mem = Counters()
        mem.cb = c.sizeof(mem)
        assert c.windll.psapi.GetProcessMemoryInfo(handle, c.byref(mem), mem.cb)
        return tick(), (arr[2]+arr[3])/1e7, mem.rss/1048576

    def close(self):
        try:
            self.key(ord("Q"))
            assert self.proc.wait(timeout=8) == 0
        finally:
            self.release()

    def release(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            self.proc.wait()
        if self.original:
            gdi.SelectObject(self.mem, self.original)
        if self.bmp:
            gdi.DeleteObject(t.HBITMAP(self.bmp))
        if self.mem:
            gdi.DeleteDC(self.mem)
