"""Optional desktop acceptance with Playwright Chromium on a loopback-only session."""
import json
import subprocess
import sys
import tempfile
from contextlib import ExitStack
from pathlib import Path

from playwright.sync_api import sync_playwright

exe = Path(sys.argv[1]).resolve()


def start(*args):
    proc = subprocess.Popen([exe, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE)
    cleanup.callback(proc.wait, timeout=5)
    cleanup.callback(proc.kill)
    return proc


def send(line):
    client.stdin.write((line + "\n").encode())
    client.stdin.flush()


def connect():
    page.select_option("#ip", "127.0.0.1")
    page.click("#start")
    page.wait_for_selector("#address")
    addr = page.inner_text("#address")
    assert addr.startswith("127.0.0.1:")
    peer = start("join", addr, "--save", str(record))
    page.wait_for_selector("#code")
    code = page.inner_text("#code")
    assert code and peer.stderr.readline().decode().strip().endswith(code)
    return peer


with ExitStack() as cleanup:
    tmp = cleanup.enter_context(tempfile.TemporaryDirectory())
    record = Path(tmp) / "case.jsonl"
    pw = cleanup.enter_context(sync_playwright())
    browser = pw.chromium.launch(executable_path=sys.argv[2] if len(sys.argv) > 2 else None)
    cleanup.callback(browser.close)
    page = browser.new_page(viewport={"width": 1024, "height": 780})
    errors = []
    page.on("pageerror", lambda err: errors.append(err))
    page.set_default_timeout(12000)
    host = start("gui", "--no-open")
    page.goto(host.stderr.readline().decode().split()[1])
    page.wait_for_selector("#start")
    assert "#" not in page.url
    page.set_viewport_size({"width": 320, "height": 720})
    page.emulate_media(color_scheme="dark")
    page.keyboard.press("Tab")
    assert page.evaluate("document.activeElement.id") == "language"
    page.select_option("#language", "en")
    page.wait_for_selector("text=Start a support session")
    assert page.inner_text("#minutes option:checked") == "30 minutes"
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert page.evaluate("getComputedStyle(document.body).backgroundColor") == "rgb(15, 26, 24)"
    page.focus("#checkup")
    page.keyboard.press("Enter")
    page.wait_for_selector("#download", timeout=300000)
    assert page.inner_text("#download") == "Download redacted bundle"
    page.click("summary")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    preview = page.text_content("#preview")
    assert len(preview.splitlines()) == 9
    with page.expect_download() as download:
        page.click("#download")
    assert download.value.path().read_bytes() == preview.encode()
    page.click("#stop")
    page.wait_for_selector("#start")
    assert not page.text_content("#preview")
    page.select_option("#language", "zh-CN")
    page.wait_for_selector("text=开启现场协助")
    page.emulate_media(color_scheme="light")
    page.set_viewport_size({"width": 1024, "height": 780})
    client = connect()
    page.click("#stop")
    send("YES")
    assert client.wait(timeout=5) != 0 and not record.exists()
    page.wait_for_selector("text=已拒绝连接")
    client = connect()
    send("YES")
    page.click("#pair")
    page.wait_for_selector("#pause")
    assert "MendLAN" in page.inner_text("#machine")
    assert page.is_visible("#access")
    send("system")
    page.wait_for_selector("#tasks >> text=已完成")
    send("logs --messages --limit 1")
    page.wait_for_selector("#logReject")
    page.select_option("#language", "en")
    page.wait_for_selector("text=Share this page of log text?")
    assert "Task #" in page.inner_text("#logScope")
    page.select_option("#language", "zh-CN")
    page.click("#logReject")
    page.wait_for_selector("text=未获授权")
    page.click("#review")
    page.wait_for_selector("text=撤销审批并停止命令")
    send("exec echo browser-test")
    page.wait_for_selector("#line")
    assert page.inner_text("#line") == "echo browser-test"
    page.click("#deny")
    page.wait_for_selector("#line", state="hidden")
    page.click("#pause")
    page.wait_for_selector("text=恢复只读诊断")
    page.click("#pause")
    page.wait_for_selector("text=开启逐条审批")
    page.set_viewport_size({"width": 390, "height": 820})
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    first_record = record
    for mode, outcome in [("close", "维修端已结束协助"), ("kill", "协助连接中断"), ("owner", "你已结束协助")]:
        if mode == "close":
            send("close")
        elif mode == "kill":
            client.kill()
        else:
            page.click("#stop")
        client.wait(timeout=9)
        page.wait_for_selector("text=" + outcome)
        for name in ["activity", "tasks", "line", "logScope", "code", "address"]:
            assert not page.text_content("#" + name), name
        record = Path(tmp) / (mode + ".jsonl")
        client = connect()
        send("YES")
        page.click("#pair")
        page.wait_for_selector("#pause")
    send("close")
    page.wait_for_selector("#start")
    page.select_option("#ip", "127.0.0.1")
    page.click("#start")
    page.wait_for_selector("#address")
    client = start("session", page.inner_text("#address"))
    page.wait_for_selector("#code")
    assert client.stderr.readline().decode().strip().endswith(page.inner_text("#code"))
    send("YES")
    page.click("#pair")
    page.wait_for_selector("#allowAi")
    assert not page.is_visible("#review")
    handle = json.loads(client.stdout.readline())["session"]
    def allowed():
        return json.loads(subprocess.check_output([exe, "ctl", handle, "status"]))["ai_allowed"]
    assert not allowed()
    page.click("#allowAi")
    page.wait_for_selector("#denyAi")
    assert allowed()
    page.click("#denyAi")
    page.wait_for_selector("#allowAi")
    assert not allowed()
    page.close()
    assert host.wait(timeout=6) == 0
    client.wait(timeout=9)
    assert not errors
    rows = [json.loads(row) for row in first_record.read_bytes().splitlines()]
    assert [r["kind"] for r in rows] == ["system"]
    print("Browser refusal, pairing, diagnostics, both denials, pause, narrow layout and close passed")
