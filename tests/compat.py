"""Use a trusted historical binary and a stable binary on local loopback only."""
import json
import re
import subprocess
import sys
from contextlib import ExitStack


def start(exe, action, address):
    p = subprocess.Popen([exe, action, address], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cleanup.callback(p.wait, timeout=5)
    cleanup.callback(p.kill)
    return p


def prompt(proc, prefix):
    for line in proc.stderr:
        if line.startswith(prefix):
            return line.strip()
    raise AssertionError(prefix)


def send(proc, line):
    proc.stdin.write(line + b"\n")
    proc.stdin.flush()


def event(name):
    obj = json.loads(client.stdout.readline())
    assert obj["event"] == name
    return obj


current, old = sys.argv[1:]
version = subprocess.check_output([old, "--version"]).decode().strip().split()[-1]
assert re.fullmatch(r"0\.[6-9]\.\d+", version)
for host_exe, client_exe in [(old, current), (current, old)]:
    with ExitStack() as cleanup:
        host = start(host_exe, "host", "127.0.0.1:0")
        address = prompt(host, b"Waiting on").split()[2].decode()
        assert address.startswith("127.0.0.1:")
        client = start(client_exe, "join", address)
        assert prompt(host, b"Compare BOTH") == prompt(client, b"Compare BOTH")
        for p in (host, client):
            send(p, b"YES")
        info = event("status")
        assert (info.get("protocol") == 1) == (host_exe == current)
        if client_exe == current:
            for field, action in [("inspect", b"system"), ("logs", b"logs --hours 1")]:
                if not info.get(field):
                    send(client, action)
                    assert event("rejected")["reason"] == "unsupported"
        send(host, b"pause")
        assert event("status")["paused"]
        send(client, b"diagnose 1")
        assert event("rejected")["reason"] == "paused"
        send(host, b"resume")
        assert not event("status")["paused"]
        send(client, b"close")
        event("closed")
        assert host.wait(timeout=6) == client.wait(timeout=6) == 0
print(version, "both directions passed")
