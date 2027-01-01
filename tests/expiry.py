"""Wall-clock checks for v1 release candidates. No command or log text requested."""
import http.client
import json
import subprocess
import sys
import time
from contextlib import ExitStack
from urllib.parse import urlsplit


def start(*args):
    proc = subprocess.Popen([sys.argv[1], *args], stdin=subprocess.PIPE,
                            stderr=subprocess.PIPE, stdout=subprocess.PIPE)
    cleanup.callback(proc.wait, timeout=5)
    cleanup.callback(proc.kill)
    return proc


def prompt(p, prefix):
    for line in p.stderr:
        if line.startswith(prefix):
            return line.strip()
    raise AssertionError(prefix)


with ExitStack() as cleanup:
    gui = start("gui", "--no-open")
    url = urlsplit(prompt(gui, b"Open ").split()[1].decode())
    assert url.hostname == "127.0.0.1"
    conn = http.client.HTTPConnection(url.netloc, timeout=4)
    conn.request("POST", "/api", headers={
        "Origin": "http://" + url.netloc, "Authorization": "Bearer " + url.fragment,
        "X-Session": "0", "X-MendLAN": json.dumps(dict(
            action="start", ip="127.0.0.1", minutes=1, announce=False))})
    state = json.load(conn.getresponse())
    assert state["state"]["phase"] == "waiting"
    conn.close()
    origin = time.monotonic()
    stale = start("host", "127.0.0.1:0")
    peer = start("join", prompt(stale, b"Waiting on").split()[2].decode())
    assert prompt(stale, b"Compare BOTH") == prompt(peer, b"Compare BOTH")
    host = start("host", "127.0.0.1:0", "--minutes", "1")
    client = start("join", prompt(host, b"Waiting on").split()[2].decode())
    assert prompt(host, b"Compare BOTH") == prompt(client, b"Compare BOTH")
    managed_host = start("host", "127.0.0.1:0", "--minutes", "1")
    manager = start("session", prompt(managed_host, b"Waiting on").split()[2].decode())
    assert prompt(managed_host, b"Compare BOTH") == prompt(manager, b"Compare BOTH")
    paired = time.monotonic()
    for p in [host, client, managed_host, manager]:
        p.stdin.write(b"YES\n")
        p.stdin.flush()
    assert json.loads(client.stdout.readline())["event"] == "status"
    handle = json.loads(manager.stdout.readline())["session"]
    assert gui.wait(timeout=22) == 0 and time.monotonic() - origin >= 14
    print("GUI heartbeat expired")
    assert stale.wait(timeout=60) != 0 and peer.wait(timeout=8) != 0
    assert time.monotonic() - origin >= 59
    assert host.wait(timeout=10) == client.wait(timeout=10) == 0
    assert json.loads(client.stdout.readline())["event"] == "closed"
    assert managed_host.wait(timeout=8) == manager.wait(timeout=8) == 0
    assert subprocess.run([sys.argv[1], "ctl", handle, "status"], capture_output=True).returncode != 0
    assert 59 <= time.monotonic() - paired < 80
    print("Unanswered pairing refused and attended session expired")
