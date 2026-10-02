"""drafftink Tauri 版真机探针（自 windows-gui-e2e-probe/scripts/probe.py 改）。

与原版的差异（都是 Tauri/WebView2 逼出来的）：
- **打字用 SendInput + KEYEVENTF_UNICODE**，不是 PostMessage(WM_CHAR)：WebView2 是
  Chromium 内核，只认真实 OS 输入，PostMessage 的 WM_CHAR 会被丢掉。
- **捕获 stdout/stderr 到文件**：debug 版（windows_subsystem 只在 release 生效）会把
  println! 打到控制台，管道里能直接抓到「✅ P2P 已启动」这行，比截图更硬。
- 支持自定义 cwd / env（用临时数据目录跑，绝不碰老师真实的 hw.db）。

用法：python probe_tauri.py <exe> <输出目录> <数据目录> '<steps JSON>'
坐标是相对窗口左上角的物理像素。
"""
import ctypes
import ctypes.wintypes as wt
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

EXE = Path(sys.argv[1])
OUTDIR = Path(sys.argv[2])
DATADIR = Path(sys.argv[3])
STEPS = json.loads(sys.argv[4])
OUTDIR.mkdir(parents=True, exist_ok=True)
DATADIR.mkdir(parents=True, exist_ok=True)

user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32
kernel32 = ctypes.windll.kernel32

try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception as exc:  # pragma: no cover
    print("dpi awareness failed:", exc)

user32.SetWindowPos.argtypes = [wt.HWND, wt.HWND, ctypes.c_int, ctypes.c_int,
                                ctypes.c_int, ctypes.c_int, ctypes.c_uint]
user32.SetWindowPos.restype = wt.BOOL
user32.SetForegroundWindow.argtypes = [wt.HWND]
user32.BringWindowToTop.argtypes = [wt.HWND]
user32.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
user32.mouse_event.argtypes = [wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, ctypes.c_void_p]
user32.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
user32.GetWindowDC.argtypes = [wt.HWND]
user32.GetDC.argtypes = [wt.HWND]
user32.GetDC.restype = wt.HDC
user32.GetWindowDC.restype = wt.HDC
user32.PrintWindow.argtypes = [wt.HWND, wt.HDC, ctypes.c_uint]
user32.PrintWindow.restype = wt.BOOL
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetForegroundWindow.restype = wt.HWND
user32.AttachThreadInput.argtypes = [wt.DWORD, wt.DWORD, wt.BOOL]
kernel32.GetCurrentThreadId.restype = wt.DWORD
gdi32.CreateCompatibleDC.argtypes = [wt.HDC]
gdi32.CreateCompatibleDC.restype = wt.HDC
gdi32.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = wt.HANDLE
gdi32.SelectObject.argtypes = [wt.HDC, wt.HANDLE]
gdi32.SelectObject.restype = wt.HANDLE
gdi32.BitBlt.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                         wt.HDC, ctypes.c_int, ctypes.c_int, wt.DWORD]
gdi32.GetDIBits.argtypes = [wt.HDC, wt.HANDLE, wt.UINT, wt.UINT, ctypes.c_void_p,
                            ctypes.c_void_p, wt.UINT]
gdi32.DeleteObject.argtypes = [wt.HANDLE]
gdi32.DeleteDC.argtypes = [wt.HDC]
user32.ReleaseDC.argtypes = [wt.HWND, wt.HDC]

KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_UNICODE = 0x0004
MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP = 0x0002, 0x0004
PW_RENDERFULLCONTENT = 0x2
SRCCOPY = 0x00CC0020
VK = {"ESC": 0x1B, "ENTER": 0x0D, "TAB": 0x09, "DOWN": 0x28, "UP": 0x26, "SPACE": 0x20,
      "BACK": 0x08}


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD),
                ("time", wt.DWORD), ("dwExtraInfo", ctypes.POINTER(wt.ULONG))]


class _INPUTUNION(ctypes.Union):
    _fields_ = [("ki", KEYBDINPUT), ("pad", ctypes.c_byte * 24)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUTUNION)]


user32.SendInput.argtypes = [wt.UINT, ctypes.POINTER(INPUT), ctypes.c_int]
user32.SendInput.restype = wt.UINT


def type_unicode(text):
    """真键盘 Unicode 注入（WebView2 只认真实输入）。"""
    for ch in text:
        for flags in (KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP):
            inp = INPUT(type=1)
            inp.u.ki = KEYBDINPUT(0, ord(ch), flags, 0, None)
            user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))
            time.sleep(0.05)


def press(vk_name):
    vk = VK[vk_name]
    for flags in (0, KEYEVENTF_KEYUP):
        inp = INPUT(type=1)
        inp.u.ki = KEYBDINPUT(vk, 0, flags, 0, None)
        user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))
        time.sleep(0.08)


log = (OUTDIR / "app-stdout.log").open("w", encoding="utf-8", errors="replace")
env = dict(os.environ)
env["HW_DB_URL"] = "sqlite://./hw.db"
env["RUST_BACKTRACE"] = "1"
proc = subprocess.Popen([str(EXE)], cwd=str(DATADIR), stdout=log, stderr=subprocess.STDOUT,
                        env=env, creationflags=0)
time.sleep(7)

hwnds = []


def enum_cb(hwnd, _):
    pid = wt.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if pid.value == proc.pid and user32.IsWindowVisible(hwnd):
        hwnds.append(hwnd)
    return True


user32.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, wt.HWND, wt.LPARAM)(enum_cb), 0)
if not hwnds:
    print("NO_WINDOW_FOUND")
    proc.terminate()
    sys.exit(2)
hwnd = hwnds[0]
rect = wt.RECT()
user32.GetWindowRect(hwnd, ctypes.byref(rect))
w, h = rect.right - rect.left, rect.bottom - rect.top
user32.SetWindowPos(hwnd, wt.HWND(-1), 0, 0, w, h, 0x0040)
user32.BringWindowToTop(hwnd)
fg = user32.GetForegroundWindow()
user32.AttachThreadInput(kernel32.GetCurrentThreadId(),
                        user32.GetWindowThreadProcessId(fg, None), True)
user32.SetForegroundWindow(hwnd)
user32.AttachThreadInput(kernel32.GetCurrentThreadId(),
                        user32.GetWindowThreadProcessId(fg, None), False)
# 抢前台最稳的是在窗口内点一下（真实点击 → 系统真的激活它）
user32.SetCursorPos(40, 40)
user32.mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
user32.mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
time.sleep(1.0)
user32.GetWindowRect(hwnd, ctypes.byref(rect))
print(f"window {w}x{h} at {rect.left},{rect.top} fg={user32.GetForegroundWindow() == hwnd}")


class BMIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", ctypes.c_long), ("biHeight", ctypes.c_long),
                ("biPlanes", wt.WORD), ("biBitCount", wt.WORD), ("biCompression", wt.DWORD),
                ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", ctypes.c_long),
                ("biYPelsPerMeter", ctypes.c_long), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


class BMI(ctypes.Structure):
    _fields_ = [("bmiHeader", BMIH), ("bmiColors", wt.DWORD * 3)]


def capture(name):
    """WebView2 走 DirectComposition，PrintWindow 抓不到（只有白屏）→ 改抓屏幕。

    前提是窗口已置顶激活（脚本开头做过），否则抓到的是压在上面的别的窗口。
    """
    hdc_screen = user32.GetDC(None)
    hdc_mem = gdi32.CreateCompatibleDC(hdc_screen)
    hbm = gdi32.CreateCompatibleBitmap(hdc_screen, w, h)
    gdi32.SelectObject(hdc_mem, hbm)
    gdi32.BitBlt(hdc_mem, 0, 0, w, h, hdc_screen,
                 rect.left, rect.top, SRCCOPY)
    bi = BMI()
    bi.bmiHeader.biSize = ctypes.sizeof(BMIH)
    bi.bmiHeader.biWidth = w
    bi.bmiHeader.biHeight = -h
    bi.bmiHeader.biPlanes = 1
    bi.bmiHeader.biBitCount = 32
    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(hdc_mem, hbm, 0, h, buf, ctypes.byref(bi), 0)
    gdi32.DeleteObject(hbm)
    gdi32.DeleteDC(hdc_mem)
    user32.ReleaseDC(None, hdc_screen)
    img = Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB")
    p = OUTDIR / f"ui-{name}.png"
    img.save(p)
    print("captured", p)
    return img


def click(x, y):
    # 先挪开再挪回来：只 SetCursorPos 到已在的位置不产生 WM_MOUSEMOVE
    user32.SetCursorPos(rect.left + x + 40, rect.top + y + 40)
    time.sleep(0.15)
    user32.SetCursorPos(rect.left + x, rect.top + y)
    time.sleep(0.15)
    user32.mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.06)
    user32.mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    time.sleep(0.35)


try:
    for step in STEPS:
        if "capture" in step:
            capture(step["capture"])
        if "click" in step:
            click(*step["click"])
        if "type" in step:
            type_unicode(step["type"])
        if "key" in step:
            press(step["key"])
        time.sleep(step.get("wait", 0.4))
    time.sleep(2)
    capture("final")
finally:
    proc.terminate()
    try:
        proc.wait(timeout=8)
    except Exception:
        proc.kill()
    log.flush()
    log.close()
    print("---- app stdout ----")
    print((OUTDIR / "app-stdout.log").read_text(encoding="utf-8", errors="replace")[-3000:])
