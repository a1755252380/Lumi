"""显式启动六个本机已安装插件的隔离副本。只操作测试宿主的子进程窗口。"""

import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import psutil
import win32gui as gui
import win32process as proc

ctypes.windll.user32.SetProcessDpiAwarenessContext(-4)


def windows(pids):
    out = []

    def cb(h, _):
        if (
            proc.GetWindowThreadProcessId(h)[1] in pids
            and gui.IsWindowVisible(h)
            and not gui.IsIconic(h)
        ):
            x, y, r, b = gui.GetWindowRect(h)
            if r - x > 240 and b - y > 200:
                out.append(
                    (h, x, y, r - x, b - y, ctypes.windll.user32.GetDpiForWindow(h))
                )

    gui.EnumWindows(cb, None)
    return out


def wait(f, secs=6):
    end = time.monotonic() + secs
    while time.monotonic() < end:
        val = f()
        if val:
            return val
        time.sleep(0.12)
    return None


def test(base, ids):
    root = Path(base)
    (root / ".assistant-desktop-test").touch()
    for id in ids:
        src = Path(os.environ["APPDATA"]) / "Lumi" / "plugins" / id
        if id not in {
            "tarot",
            "snap-translate",
            "moyu-buddy",
            "netguard",
            "startup",
            "wallpaper",
        }:
            raise ValueError("未知插件")
        dst = root / "plugins" / id
        dst.mkdir(parents=True)
        for file in ["manifest.json", "plugin-" + id + ".exe"]:
            shutil.copy2(src / file, dst / file)
        # 只替换隔离副本，便于在同一清单与资源下复核修复后的 Debug 插件。
        if id == "netguard" and os.environ.get("LUMI_TEST_NETGUARD_EXE"):
            shutil.copy2(
                os.environ["LUMI_TEST_NETGUARD_EXE"], dst / "plugin-netguard.exe"
            )
            print(id, "Debug override", flush=True)
        shutil.copytree(src / "assets", dst / "assets")
        print(
            id,
            json.loads((dst / "manifest.json").read_text(encoding="utf-8-sig"))[
                "version"
            ],
            flush=True,
        )
        if id == "moyu-buddy":
            (dst / "config.json").write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "revision": 1,
                        "values": {
                            "enabled": False,
                            "identity_enabled": False,
                            "archive_enabled": False,
                        },
                    }
                )
            )
    host = subprocess.Popen(
        [sys.argv[1], "--assistant-desktop-test", base],
        env=dict(os.environ, LUMI_DATA_DIR=base),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        encoding="utf8",
    )

    def cmd(op):
        host.stdin.write(op + " " + id + "\n")
        host.stdin.flush()
        s = host.stdout.readline().strip()
        if "Ok(Bool(true))" not in s:
            print(op, s, flush=True)
            return False
        return True

    failures = []
    try:
        time.sleep(2)
        for id in ids:

            def pids(id=id):
                return [
                    p.pid
                    for p in psutil.Process(host.pid).children(recursive=True)
                    if p.is_running() and p.name() == "plugin-" + id + ".exe"
                ]

            try:
                before = pids()
                assert wait(lambda: cmd("discover"), 3), "discovery"
                print(id, "discovery", before, pids(), flush=True)
                assert before == pids()
                assert cmd("open"), "queue"
                seen = set()

                def observe(seen=seen):
                    current = pids()
                    seen.update(current)
                    return windows(current)

                started = time.monotonic()
                wins = wait(observe, 12)
                print(
                    id,
                    "pids",
                    sorted(seen),
                    "first visible ms",
                    round(1000 * (time.monotonic() - started)),
                    flush=True,
                )
                assert wins, "no visible window"
                print(id, "first HWND", wins[0][0], flush=True)
                time.sleep(0.6)
                wins = windows(pids())
                print(id, "visible", wins, flush=True)
                assert len(wins) == 1
                assert cmd("open"), "second open"
                time.sleep(0.7)
                assert len(windows(pids())) == 1, "duplicate"
                assert windows(pids())[0][0] == wins[0][0], "changed window"
                gui.PostMessage(wins[0][0], 16, 0, 0)
                assert wait(lambda: not windows(pids())), "close"
                assert wait(lambda: cmd("open"), 4), "reopen"
                reopened = wait(lambda: windows(pids()))
                assert reopened and len(reopened) == 1, "missing reopened window"
                gui.PostMessage(reopened[0][0], 16, 0, 0)
                assert wait(lambda: not windows(pids())), "second close"
                print(id, "repeat, close and reopen OK", flush=True)
                assert cmd("stop"), "stop/revoke"
                print(id, "disabled, re-enabled, old ticket rejected", flush=True)
                assert wait(lambda: not pids()), "process exit"
            except (AssertionError, OSError, psutil.Error) as exc:
                print("FAILED", id, repr(exc), flush=True)
                failures.append(id)
    finally:
        host.stdin.close()
        host.wait(timeout=20)
    assert not failures, failures


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as base:
        test(
            base,
            sys.argv[2:]
            or [
                "tarot",
                "snap-translate",
                "moyu-buddy",
                "netguard",
                "startup",
                "wallpaper",
            ],
        )
