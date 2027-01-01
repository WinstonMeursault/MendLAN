"""Synthetic operator tools and a real foreground pairing, over loopback only."""
import json
import subprocess
import sys
from contextlib import ExitStack

exe = sys.argv[1]


def start(*args):
    p = subprocess.Popen([exe, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cleanup.callback(p.wait, timeout=5)
    cleanup.callback(p.kill)
    return p


def send(p, line):
    p.stdin.write((line + "\n").encode())
    p.stdin.flush()


def ctl(*args):
    out = subprocess.run([exe, "ctl", handle, *args], capture_output=True, timeout=12)
    assert not out.returncode, out.stderr
    return json.loads(out.stdout)


def wait_for(check):
    for _ in range(80):
        if check():
            return
        import time
        time.sleep(.1)
    raise AssertionError("state timeout")


with ExitStack() as cleanup:
    owner = start("host", "127.0.0.1:0")
    address = owner.stderr.readline().split()[2].decode()
    manager = start("session", address)
    code = manager.stderr.readline()
    assert code.startswith(b"Compare BOTH") and any(line == code for line in owner.stderr)
    for p in (owner, manager):
        send(p, "YES")
    handle = json.loads(manager.stdout.readline())["session"]
    assert len(handle) == 32 and not ctl("status")["paused"]
    for args in [["exec", "echo"], ["logs", "--messages"], ["task", "0"]]:
        assert subprocess.run([exe, "ctl", handle, *args], capture_output=True).returncode != 0
    task = str(ctl("inspect", "system")["id"])
    wait_for(lambda: ctl("task", task)["event"] == "completed")
    assert ctl("task", task)["result"]["boot_utc"]
    assert ctl("checkup")["event"] == "checkup_started"
    wait_for(lambda: len(ctl("status")["tasks"]) > 1)
    ctl("cancel-checkup")
    send(owner, "pause")
    wait_for(lambda: ctl("status")["paused"])
    assert ctl("task", task)["reason"] == "paused"
    send(owner, "resume")
    wait_for(lambda: not ctl("status")["paused"])
    assert ctl("task", task)["reason"] == "not_found"
    assert ctl("close")["event"] == "closed"
    assert manager.wait(timeout=8) == owner.wait(timeout=8) == 0
    assert subprocess.run([exe, "ctl", handle, "status"], capture_output=True).returncode != 0
print("Separate tool processes, pause, cancellation, result expiry and close passed")
