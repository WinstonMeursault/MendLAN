"""Bounded monitor, partial metrics, operator export and owner cancellation."""
import json
from contextlib import ExitStack
from pathlib import Path
import subprocess
import sys
import tempfile
import time

exe = sys.argv[1]
for args in [["--interval","0"],["--duration","0"],["--duration","122"],["--interval","61"],["--duration","3"]]:
    assert subprocess.run([exe,"monitor",*args],capture_output=True, timeout=5).returncode != 0

def start(*args):
    p = subprocess.Popen([exe,*args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cleanup.callback(p.wait, timeout=5)
    cleanup.callback(p.kill)
    return p

def send(p, line):
    p.stdin.write((line+"\n").encode())
    p.stdin.flush()

def receive(kind):
    while True:
        event = json.loads(client.stdout.readline())
        if event["event"] == kind:
            return event
        assert event["event"] == "status", event["event"]

with ExitStack() as cleanup:
    folder = Path(cleanup.enter_context(tempfile.TemporaryDirectory()))
    path = folder / "metrics.jsonl"
    owner = start("host","127.0.0.1:0")
    client = start("join",owner.stderr.readline().split()[2].decode(),"--save",str(path))
    code = client.stderr.readline()
    assert code.startswith(b"Compare BOTH") and any(line == code for line in owner.stderr)
    for p in [owner,client]:
        send(p,"YES")
    assert receive("status")["monitor"]
    send(client,"monitor --interval 2 --duration 3600")
    assert receive("rejected")["reason"]=="invalid_monitor"
    before=time.monotonic()
    send(client,"monitor --interval 3 --duration 6")
    assert receive("started")["kind"]=="monitor"
    data=receive("completed")["result"]
    assert 5.8 <= time.monotonic()-before < 15
    assert len(data["samples"])==2 and data["duration"]==6
    assert any(s["cpu_percent"] is not None and s["memory_used_bytes"] for s in data["samples"]),data
    send(client,"status")
    receive("status")  # the previous response has now been flushed to --save
    assert json.loads(path.read_bytes())["result"]==data
    summary=json.loads(subprocess.check_output([exe,"report",str(path),"--format","summary"]))
    timeline=summary["records"][0]["performance_timeline"]
    assert len(timeline["metrics"]["cpu_percent"]["chart"])==2
    send(client,"monitor")
    task=receive("started")["id"]
    send(owner,"cancel "+str(task))
    assert receive("cancelled")["result"] is None
    send(client,"monitor")
    receive("started")
    client.kill()
    assert owner.wait(timeout=12) is not None
print("Monitor timing, saved metrics, owner cancellation and disconnect passed")
