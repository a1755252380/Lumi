"""隔离双窗口回归，参数为宿主、设置中心的 Rust 单元测试可执行文件。"""

import json
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import ExitStack
from pathlib import Path

import psutil
import win32api
from plugins import gui, wait, windows


def run(base, stack):
    root = Path(base)
    (root / ".assistant-desktop-test").touch()
    for source, name in zip(sys.argv[1:3], ["lumi.exe", "lumi-settings.exe"]):
        shutil.copyfile(source, root / name)

    def launch(role, case, env):
        binary = "lumi.exe" if role == "host" else "lumi-settings.exe"
        child = subprocess.Popen(
            [
                root / binary,
                "--ignored",
                "--exact",
                case,
                "--nocapture",
                "--test-threads=1",
            ],
            env=dict(
                os.environ,
                LUMI_DATA_DIR=base,
                LUMI_TEST_ROLE=role,
                SLINT_BACKEND="winit-software",
                **env,
            ),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            encoding="utf8",
        )

        def close():
            child.stdin.close()
            try:
                child.wait(4)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()

        stack.callback(close)
        lines = queue.Queue()

        def log():
            for line in child.stdout:
                lines.put(line.strip())
            lines.put(None)

        threading.Thread(target=log, daemon=True).start()

        def read(marker):
            while True:
                line = lines.get(timeout=15)
                if line is None:
                    raise RuntimeError(role + " exited")
                if marker in line:
                    return line.split(marker, 1)[1]

        read("desktop-ready")

        def ask(q, check=None):
            child.stdin.write(q + "\n")
            child.stdin.flush()
            reply = json.loads(read("receipt "))
            print(role, q, reply, flush=True)
            if check:
                assert check in str(reply), check
            return reply

        return child, ask

    host, ctl = launch(
        "host",
        "assistant::transport_tests::desktop_host",
        {"LUMI_TEST_DESKTOP_HOST": "1"},
    )

    def ui(role):
        return launch(
            role,
            "chat::assistant::desktop_test::desktop_client",
            {"LUMI_TEST_DESKTOP_PID": str(host.pid)},
        )

    a, qa = ui("chat")
    b, qb = ui("settings")
    time.sleep(0.5)
    displays = [
        win32api.GetMonitorInfo(m[0])["Work"] for m in win32api.EnumDisplayMonitors()
    ]
    assert len(displays) >= 2, "跨屏回归需要两个已启用的显示器"
    print("displays", displays, flush=True)

    def move(p, screen):
        h = wait(lambda: windows([p.pid]))[0][0]
        x, y, r, b = screen
        gui.SetWindowPos(h, 0, x + 80, y + 80, 0, 0, 0x15)
        time.sleep(0.4)
        w = windows([p.pid])[0]
        print("move", w, flush=True)
        assert x <= w[1] <= r - w[3] and y <= w[2] <= b - w[4]
        return h

    move(a, displays[0])
    move(b, displays[-1])
    for client in [a, b]:
        h = windows([client.pid])[0][0]
        gui.SetWindowPos(h, 0, -8000, -3000, 0, 0, 0x15)
        gui.PostMessage(h, 0x7E, 32, 1440 * 65536 + 2560)
        wait(lambda pid=client.pid: any(w[1] != -8000 for w in windows([pid])), 2)
        h, x, y, w, ht, dpi = windows([client.pid])[0]
        print("after topology notification", x, y, w, ht, dpi, flush=True)
        assert any(
            l <= x and t <= y and x + w <= r and y + ht <= bottom
            for l, t, r, bottom in displays
        )
    move(a, displays[0])
    qa("计时三分钟", "运行中")
    qb("#1 查看", "运行中")
    move(a, displays[-1])
    move(b, displays[0])
    qb("再加一分钟", "运行中")
    qa("button 删除任务", "任务已变化")
    qa("#1 查看", "运行中")
    assert qa("button 删除任务")[2]
    qb("button 暂停", "暂停")
    qa("button 确认执行", "任务已变化")
    qa("#1 查看", "暂停")
    qa("计时3秒", "运行中")
    qb("计时4秒", "运行中")

    def book():
        return json.loads((root / "assistant-v1.json").read_text(encoding="utf8"))

    old = book()
    proc = psutil.Process(host.pid)
    proc.suspend()
    try:
        time.sleep(5)
    finally:
        proc.resume()
    time.sleep(0.7)
    first = qb("#2 查看")
    time.sleep(0.35)
    now = book()
    print("resume", [(t["id"], t["state"], t["rev"]) for t in now["tasks"]], flush=True)
    assert old["tasks"][0] == now["tasks"][0]
    assert [x["state"] for x in now["tasks"]] == ["暂停", "待处理", "待处理"]
    ctl("notice", "2 条待处理")
    assert ctl("notice") is None
    qb("#2 查看", "待处理")
    assert book() == now
    assert "待处理" in str(first)
    # 两个窗口持有同一修订号，几乎同时提交。仅一项成功。
    from concurrent.futures import ThreadPoolExecutor

    qa("#1 查看", "暂停")
    qb("#1 查看", "暂停")
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(lambda f: f("再加一分钟"), [qa, qb]))
    assert sum("任务已变化" in str(r) for r in results) == 1
    assert book()["tasks"][0]["left"] == now["tasks"][0]["left"] + 60
    qa("计时2秒", "运行中")
    proc.suspend()
    try:
        time.sleep(3)
    finally:
        proc.resume()
    ctl("resume")
    assert wait(lambda: book()["tasks"][-1]["state"] == "待处理", 2)
    ctl("notice", "1 条待处理")
    assert ctl("notice") is None
    assert qa("切换深色")[2]
    assert qb("切换浅色")[2]
    qa("button 确认执行", "已保存到本机设置")
    qb("button 确认执行", "预览已过期")
    print("desktop pass", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as base, ExitStack() as stack:
        run(base, stack)
