"""Synthetic operator tools and a real foreground pairing, over loopback only."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path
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


def wait_for(check, attempts=80):
    for _ in range(attempts):
        if check():
            return
        import time
        time.sleep(.1)
    raise AssertionError("state timeout")


def rpc(proc, method, params):
    send(proc, json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
    response = json.loads(proc.stdout.readline())
    assert response["jsonrpc"] == "2.0" and response["id"] == 1
    return response


def initialize(client):
    proc = start("mcp", handle)
    assert "error" in rpc(proc, "tools/list", {})
    params = {"protocolVersion": "2025-11-25", "clientInfo": {"name": client, "version": "1"}, "capabilities": {}}
    assert "tools" in rpc(proc, "initialize", params)["result"]["capabilities"]
    send(proc, json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}))
    tools = rpc(proc, "tools/list", {})["result"]["tools"]
    assert {x["name"] for x in tools} == {"mendlan_" + k for k in
        ["status", "checkup", "diagnose", "inspect", "monitor", "logs", "logs_next", "report", "incident", "diff", "task", "cancel", "cancel_checkup", "close"]}
    return proc


def tool(name, **args):
    result = rpc(client, "tools/call", {"name":"mendlan_" + name, "arguments":args})["result"]
    return json.loads(result["content"][0]["text"])


with ExitStack() as cleanup:
    saved = Path(cleanup.enter_context(tempfile.TemporaryDirectory())) / "managed.jsonl"
    owner = start("host", "127.0.0.1:0")
    address = owner.stderr.readline().split()[2].decode()
    manager = start("session", address, "--save", str(saved))
    code = manager.stderr.readline()
    assert code.startswith(b"Compare BOTH") and any(line == code for line in owner.stderr)
    import threading
    for p in (owner, manager):
        threading.Thread(target=p.stderr.read, daemon=True).start()
        send(p, "YES")
    handle = json.loads(manager.stdout.readline())["session"]
    assert len(handle) == 32 and not ctl("status")["paused"]
    for args in [["exec", "echo"], ["logs", "--messages"], ["task", "0"]]:
        assert subprocess.run([exe, "ctl", handle, *args], capture_output=True).returncode != 0
    task = str(ctl("inspect", "system")["id"])
    wait_for(lambda: ctl("task", task)["event"] == "completed")
    assert ctl("task", task)["result"]["boot_utc"]
    assert ctl("checkup", "gpu")["focus"] == "gpu"
    wait_for(lambda: len(ctl("status")["tasks"]) > 1)
    assert any(t["focus"] == "gpu" for t in ctl("status")["tasks"])
    ctl("cancel-checkup")
    send(owner, "pause")
    wait_for(lambda: ctl("status")["paused"])
    assert ctl("task", task)["reason"] == "paused"
    send(owner, "resume")
    wait_for(lambda: not ctl("status")["paused"])
    assert ctl("task", task)["reason"] == "not_found"
    client = initialize("client-one")
    assert tool("status")["reason"] == "owner_ai_approval_required"
    assert tool("incident", at="2026-01-01T00:00:00Z", ids=[1])["reason"] == "owner_ai_approval_required"
    assert tool("report", ids=[1])["reason"] == "owner_ai_approval_required"
    assert tool("diff", before=[1], after=[2])["reason"] == "owner_ai_approval_required"
    for name, args in [("exec", {}), ("logs", {"messages": True}), ("logs", {"limit": 21}),
                        ("task", {"id": 0}), ("inspect", {"topic": "hardware", "path": "secret"}),
                        ("report", {"ids":[]}), ("report", {"ids":[1, 1]}), ("report", {"ids":[1], "path":"bad"}),
                        ("diff", {"before":[1], "after":[1]}), ("status", {"action": "close"})]:
        assert "error" in rpc(client, "tools/call", {"name":"mendlan_" + name, "arguments":args})
    send(owner, "ALLOW AI")
    wait_for(lambda: ctl("status")["ai_allowed"])
    # Cancelled workers can still occupy a slot while the OS reaps them.
    def hardware_started():
        global task
        result = tool("inspect", topic="hardware")
        if result.get("reason") == "busy":
            return False
        task = result["id"]
        return True
    wait_for(hardware_started)
    client.kill()
    client.wait(timeout=4)
    client = initialize("client-two")
    wait_for(lambda: tool("task", id=task)["event"] == "completed")
    hardware = tool("task", id=task)["result"]
    assert hardware["memory_bytes"]
    sensors = tool("inspect", topic="performance")["id"]
    wait_for(lambda: tool("task", id=sensors)["event"] == "completed", 250)
    performance = tool("task", id=sensors)["result"]
    assert performance["gpu_provider"] in ("none", "ioreg", "amdgpu", "nvidia-smi")
    selected = tool("report", ids=[task, sensors])["records"]
    assert selected[1]["data"]["gpu_provider"] == performance["gpu_provider"]
    for key in ("physical_cores", "logical_processors", "memory_modules", "gpu_driver_versions"):
        if key in hardware:
            assert selected[0]["data"][key] == hardware[key]
    log = tool("logs", hours=1, limit=1)["id"]
    wait_for(lambda: tool("task", id=log)["event"] == "completed")
    assert "message" not in json.dumps(tool("task", id=log)["result"]["events"])
    assert tool("logs_next", id=task)["reason"] == "no_next_page"
    exact = tool("logs", around="2026-01-01T09:00:00+08:00", minutes=3, level="error")["id"]
    wait_for(lambda: tool("task", id=exact)["event"] == "completed")
    result = tool("task", id=exact)["result"]
    assert result["query"]["from"] == "2026-01-01T00:57:00Z" and "next_cursor" not in result
    assert ctl("logs", "--from", "2026-01-01", "--to", "2026-01-02")["event"] == "started"
    wait_for(lambda: all(t["state"]!="started" for t in ctl("status")["tasks"]))
    sampled = tool("monitor", interval=2, duration=2)["id"]
    wait_for(lambda: tool("task", id=sampled)["event"] == "completed")
    assert len(tool("task", id=sampled)["result"]["samples"]) == 1
    diagnosis = tool("diagnose", hours=2)["id"]
    wait_for(lambda: tool("task", id=diagnosis)["event"] != "started", 750)
    data = tool("task", id=diagnosis)["result"]
    assert "findings" in data and "events" not in data
    assert tool("checkup", focus="network")["focus"] == "network"
    wait_for(lambda: not tool("status")["checkup"], 300)
    assert any(t["focus"] == "network" for t in tool("status")["tasks"])
    other = tool("inspect", topic="hardware")["id"]
    wait_for(lambda: tool("task", id=other)["event"] == "completed")
    ids = [task, log, sampled, diagnosis]
    report = tool("report", ids=ids)
    assert [r["id"] for r in report["records"]] == ids
    assert report == ctl("report", ",".join(map(str, ids)))
    diff = tool("diff", before=[task], after=[other])
    assert diff == ctl("diff", "--before", str(task), "--after", str(other))
    assert diff["topics"]["hardware"]["status"] == "compared" and "same_session" in diff["warnings"]
    assert "next_cursor" not in json.dumps(report)
    at = tool("task", id=sampled)["result"]["start_utc"]
    incident = tool("incident", at=at, ids=ids)
    assert incident == ctl("incident", "--at", at, "--ids", ",".join(map(str, ids)))
    assert any(entry["task"] == sampled for entry in incident["timeline"])
    assert "next_cursor" not in json.dumps(incident)
    send(owner, "denyai")
    wait_for(lambda: not ctl("status")["ai_allowed"])
    assert tool("task", id=task)["reason"] == "owner_ai_approval_required"
    assert ctl("task", str(task))["reason"] == "not_found"
    send(owner, "ALLOW AI")
    wait_for(lambda: ctl("status")["ai_allowed"])
    assert tool("task", id=task)["reason"] == "not_found"
    assert tool("incident", at=at, ids=ids)["reason"] == "not_found"
    assert tool("report", ids=ids)["reason"] == "not_found"
    assert tool("diff", before=[task], after=[other])["reason"] == "not_found"
    assert tool("close")["event"] == "closed"
    assert tool("status")["reason"] == "session_unavailable"
    client.stdin.close()
    assert client.wait(timeout=5) == 0
    assert manager.wait(timeout=8) == owner.wait(timeout=8) == 0
    assert "next_cursor" not in saved.read_text(encoding="utf-8")
    offline = json.loads(subprocess.check_output([exe, "report", saved, "--format", "summary"]))
    assert any(r["kind"] == "diagnose" for r in offline["records"])
    assert any(r["focus"] == "network" for r in offline["records"])
    assert subprocess.run([exe, "ctl", handle, "status"], capture_output=True).returncode != 0
print("Separate tool processes, pause, cancellation, result expiry and close passed")
