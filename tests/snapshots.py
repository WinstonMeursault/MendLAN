"""Verify bounded read-only diagnostics without printing personal hardware data."""
import json
import subprocess
import sys

exe = sys.argv[1]
for topic in ["system", "hardware", "drivers", "disk", "battery", "performance", "crash", "network"]:
    p = subprocess.run([exe, "inspect", topic], capture_output=True, timeout=35)
    result = json.loads(p.stdout)
    assert result["topic"] == topic and len(p.stdout) < 22000
    if p.returncode:
        assert topic in ("drivers", "battery", "crash") and result.get("error") in (
            "access_denied", "unsupported", "component_missing", "collection_failed"), (topic, result.get("error"))
        print(topic, result["error"])
        continue
    assert result["platform"] in ("macos", "windows", "linux") and result["collected_utc"]
    if topic == "hardware":
        assert result["memory_bytes"] > 0 and result["cpu"]
    if topic == "disk":
        assert result.get("volumes") or result.get("system_volume_bytes", 0) > 0
    if topic == "performance":
        assert result.get("available_memory_bytes") or result.get("used_memory_bytes_approx")
    if topic == "system":
        assert result["boot_utc"] and result["build"]
    for key in ["serial", "username", "hostname", "path", "message", "instance_id"]:
        assert '"' + key + '"' not in p.stdout.decode().lower()
    print(topic, result.get("issue", "ok"), result.get("issues", []))
assert subprocess.run([exe, "inspect", "shell"], capture_output=True).returncode != 0

# Exercise the live path without printing log records or device details.
p = subprocess.run([exe, "incident", "--at", "2026-01-01T08:15:00+08:00", "--minutes", "1"],
                   capture_output=True, timeout=110, check=True)
incident = json.loads(p.stdout)
assert incident["at"] == "2026-01-01T00:15:00Z"
assert len(incident["timeline"]) <= 64
assert {r["kind"] for r in incident["coverage"]} == {"system", "crash", "logs"}
assert sum(r["kind"] == "logs" for r in incident["coverage"]) == (2 if sys.platform == "win32" else 1)
for key in ("message", "session", "next_cursor", "hostname", "path", "serial"):
    assert '"' + key + '"' not in p.stdout.decode().lower()
