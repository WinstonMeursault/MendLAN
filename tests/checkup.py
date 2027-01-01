"""One pairing, read-only checkup and offline report. Never request log messages."""
import json
from contextlib import ExitStack
from pathlib import Path
import subprocess
import sys
import tempfile


def start(*args):
    p = subprocess.Popen([sys.argv[1], *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cleanup.callback(p.wait, timeout=5)
    cleanup.callback(p.kill)
    return p


def send(p, text):
    p.stdin.write((text + "\n").encode())
    p.stdin.flush()


with ExitStack() as cleanup:
    folder = Path(cleanup.enter_context(tempfile.TemporaryDirectory()))
    path = folder / "维修.jsonl"
    owner = start("host", "127.0.0.1:0")
    client = start("join", owner.stderr.readline().split()[2].decode(), "--save", str(path))
    code = client.stderr.readline()
    assert code.startswith(b"Compare BOTH") and any(line == code for line in owner.stderr)
    for proc in (owner, client):
        send(proc, "YES")
    assert json.loads(client.stdout.readline())["event"] == "status"
    send(client, "checkup")
    running = set()
    expected = 9
    while True:
        row = json.loads(client.stdout.readline())
        if row["event"] == "started":
            assert row["kind"] not in ("log_messages", "command")
            running.add(row["id"])
            assert len(running) <= 2
        elif row["event"] in ("completed", "failed", "cancelled"):
            running.remove(row["id"])
        elif row["event"] == "checkup_finished":
            assert row["total"] == row["finished"] == expected and not running
            if expected == 9:
                expected = 2
                send(client, "checkup network")
                continue
            break
    send(client, "close")
    assert client.wait(timeout=8) == owner.wait(timeout=8) == 0
    data = json.loads(subprocess.check_output([sys.argv[1], "report", str(path), "--format", "summary"]))
    assert not data["legacy_unverified"] and len(data["records"]) == 11
    assert {r["focus"] for r in data["records"]} == {"basic", "network"}
    assert all(r["recorded_utc"] for r in data["records"])
    assert "维修报告" in subprocess.check_output([sys.argv[1], "report", str(path)]).decode()
    print("Read-only checkup and JSONL conversion passed")
