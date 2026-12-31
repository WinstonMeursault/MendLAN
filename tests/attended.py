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
    send(host, "close")
    event(client, "closed")
    assert client.wait(timeout=8) == host.wait(timeout=8) == 0
    with socket.socket() as sock:
        sock.settimeout(2)
        assert sock.connect_ex(("127.0.0.1", int(address.split(":")[1]))) != 0

print("One pairing, two redacted diagnoses, pause, resume, close and port closure passed")
