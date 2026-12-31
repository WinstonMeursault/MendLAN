"""Exercise windowed queries and one-page authorization over loopback."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from contextlib import ExitStack

exe = Path(sys.argv[1]).resolve()


def send(proc, line):
    proc.stdin.write((line + "\n").encode())
    proc.stdin.flush()


def receive(event):
    for _ in range(4):
        row = json.loads(client.stdout.readline())
        if row["event"] == event:
            return row
        assert row["event"] == "status", row["event"]
    raise AssertionError(event)


def start(*args):
    proc = subprocess.Popen([exe, *args], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cleanup.callback(proc.wait, timeout=5)
    cleanup.callback(proc.kill)
    return proc


with ExitStack() as cleanup:
    owner = start("host", "127.0.0.1:0")
    address = owner.stderr.readline().split()[2].decode()
    assert address.startswith("127.0.0.1:")
    saved = Path(cleanup.enter_context(tempfile.TemporaryDirectory())) / "记录.jsonl"
    client = start("join", address, "--save", saved)
    code = client.stderr.readline()
    assert code.startswith(b"Compare BOTH")
    assert any(line == code for line in owner.stderr)
    for p in [client, owner]:
        send(p, "YES")
    status = receive("status")
    assert status["logs"] and status["log_levels"] and status["log_cursor"]
    send(client, "logs --cursor invalid --messages")
    assert receive("rejected")["reason"] == "invalid_log_query"
    send(client, "logs --limit 100")
    assert receive("rejected")["reason"] == "invalid_log_query"
    send(client, "logs --hours 1 --limit 2 --level WaRn")
    assert receive("started")["kind"] == "logs"
    data = receive("completed")["result"]
    assert data["query"]["level"] == "warning"
    assert len(data["events"]) <= 2 and not data["query"]["messages"]
    assert all("message" not in row for row in data["events"])
    if sys.platform == "win32":
        send(client, 'logs --channel application --id 1000,1001 --hours 1')
        receive("started")
        assert receive("completed")["result"]["query"]["channel"] == "application"
    # Use an empty historical window so this test never needs real message text.
    for share in (False, True):
        send(client, "logs --around 2001-01-01T08:00:00+08:00 --minutes 1 --messages")
        task = receive("started")["id"]
        prompt = receive("status")["log_request"]
        assert prompt["id"] == task and prompt["scope"]["from"] == "2000-12-31T23:59:00Z"
        send(owner, ("SHARE " if share else "denylogs ") + str(task))
        if share:
            assert receive("completed")["result"]["query"]["messages"]
        else:
            denied = receive("failed")
            assert denied["reason"] == "access_denied" and denied["result"] is None
    entries = [json.loads(line) for line in saved.read_bytes().splitlines()]
    assert len(entries) == (2 if sys.platform == "win32" else 1)
    assert all(row["kind"] == "logs" for row in entries)
    send(client, "close")
    receive("closed")
    assert client.wait(timeout=5) == owner.wait(timeout=5) == 0
print("Metadata, scoped text refusal and separate approval passed")
