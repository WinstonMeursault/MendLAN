"""Verify the attended CLI over loopback only, using fixed test requests."""
import json
import re
import socket
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path

exe = Path(sys.argv[1]).resolve()


def start(stack, *args):
    p = subprocess.Popen([exe, *args], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    stack.callback(p.wait, timeout=10)
    stack.callback(p.kill)
    return p


def prompt(proc, text):
    for line in proc.stderr:
        if line.startswith(text):
            return line.strip()
    raise AssertionError(text)


def send(proc, text):
    proc.stdin.write((text + "\n").encode())
    proc.stdin.flush()


def event(proc, expected):
    data = json.loads(proc.stdout.readline())
    assert data["event"] == expected, (expected, data["event"])
    return data


def pair(stack):
    host = start(stack, "host", "127.0.0.1:0")
    address = prompt(host, b"Waiting on").split()[2].decode()
    assert address.startswith("127.0.0.1:")
    client = start(stack, "join", address)
    code = prompt(client, b"Compare BOTH")
    assert re.search(rb"[0-9A-F]{4}(-[0-9A-F]{4}){4}$", code)
    assert code == prompt(host, b"Compare BOTH")
    for p in (host, client):
        send(p, "YES")
    info = event(client, "status")
    assert not info["paused"] and info["tasks"] == []
    return host, client, address


with ExitStack() as cleanup:
    host, client, address = pair(cleanup)
    send(host, "pause")
    assert event(client, "status")["paused"]
    send(client, "diagnose 1")
    assert event(client, "rejected")["reason"] == "paused"
    send(host, "resume")
    assert not event(client, "status")["paused"]
    send(client, "diagnose 721")
    assert event(client, "rejected")["reason"] == "invalid_request"
    for task in (1, 2):
        send(client, "diagnose 1")
        assert event(client, "started")["id"] == task
        done = event(client, "completed")
        assert done["id"] == task
        assert "findings" in done["result"] and "events" not in done["result"]
    send(client, "jobs")
    assert [t["state"] for t in event(client, "status")["tasks"]] == ["completed"] * 2
    send(client, "capabilities")
    assert "system" in event(client,"status")["inspect"]
    send(client, "inspect system")
    assert event(client, "started")["kind"] == "system"
    assert event(client, "completed")["result"]["boot_utc"]
    send(host, "close")
    event(client, "closed")
    assert client.wait(timeout=8) == host.wait(timeout=8) == 0
    with socket.socket() as sock:
        sock.settimeout(2)
        assert sock.connect_ex(("127.0.0.1", int(address.split(":")[1]))) != 0

print("One pairing, two redacted diagnoses, pause, resume, close and port closure passed")


def submit(host, client, cmd):
    send(client, "exec " + cmd)
    ticket = event(client, "proposed")["ticket"]
    assert prompt(host, b">>> ") == b">>> " + cmd.encode()
    confirmation = prompt(host, b"Type RUN").split(b" or deny")[0][5:].decode()
    assert confirmation in (f"RUN {ticket}", f"RUN ADMIN {ticket}")
    send(host, confirmation)
    pending = event(client, "status")["review"]["pending"]
    assert pending == {"ticket": ticket, "line": cmd, "waiting_for": "operator"}
    send(client, confirmation)
    return event(client, "started")["id"]


with ExitStack() as cleanup:
    host, client, _ = pair(cleanup)
    send(client, "exec echo denied")
    assert event(client, "rejected")["reason"] == "read_only"
    send(host, "review")
    status = event(client, "status")["review"]
    assert status["enabled"]
    delay = "Start-Sleep 30" if status["shell"] == "Windows PowerShell" else "sleep 30"
    first = submit(host, client, delay)
    second = submit(host, client, "echo ready")
    assert first != second
    done = event(client, "completed")
    assert done["id"] == second and done["result"]["stdout"].strip() == "ready"
    assert not done["result"]["truncated"] and done["result"]["exit_code"] == 0
    send(client, f"cancel {first}")
    event(client, "cancelling")
    assert event(client, "cancelled")["id"] == first
    send(client, "exec echo declined")
    ticket = event(client, "proposed")["ticket"]
    assert prompt(host, b">>> ") == b">>> echo declined"
    send(host, f"deny {ticket}")
    assert event(client, "status")["review"]["pending"] is None
    third = submit(host, client, delay)
    send(host, "readonly")
    messages = [json.loads(client.stdout.readline()) for _ in range(2)]
    assert any(m["event"] == "cancelled" and m["id"] == third for m in messages)
    assert any(m["event"] == "status" and not m["review"]["enabled"] for m in messages)
    send(client, "exec echo denied")
    event(client, "rejected")
    send(client, "close")
    event(client, "closed")
    assert host.wait(timeout=8) == client.wait(timeout=8) == 0

print("Dual review, concurrent jobs, targeted cancellation and command revocation passed")

with ExitStack() as cleanup:
    host, client, _ = pair(cleanup)
    send(host, "review")
    info = event(client, "status")
    submit(host, client, "Start-Sleep 30" if info["review"]["shell"] == "Windows PowerShell" else "sleep 30")
    client.kill()
    assert host.wait(timeout=8) != 0
print("Disconnect closed the host during an active task")

# A local interrupt must stop the OS job, not just the socket.
if sys.platform != "win32":
    import signal
    import tempfile
    import time
    with tempfile.TemporaryDirectory(dir="target") as work, ExitStack() as cleanup:
        host, client, _ = pair(cleanup)
        send(host, "review")
        event(client, "status")
        submit(host, client, f"echo active > {work}/active; sleep 2; echo late > {work}/late")
        for _ in range(100):
            if (Path(work) / "active").exists():
                break
            time.sleep(0.02)
        assert (Path(work) / "active").exists()
        host.send_signal(signal.SIGINT)
        host.wait(timeout=8)
        time.sleep(2.2)
        assert not (Path(work) / "late").exists(), "child outlived local interrupt"
    print("Interrupt stopped the running process group")
