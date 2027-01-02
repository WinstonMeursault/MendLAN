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
    if topic == "network":
        assert 0 <= result["private_ipv4_count"] + result["link_local_ipv4_count"] <= result["ipv4_count"]
        assert 0 <= result["link_local_ipv6_count"] <= result["ipv6_count"]
        for key, value in result.items():
            if key.endswith("_configured"):
                assert type(value) is bool
            elif key.endswith("_count"):
                assert type(value) is int and value >= 0
            else:
                assert key in {"topic", "platform", "collected_utc", "issues"}
        if "dns_configured" in result:
            assert result["dns_configured"] == (result["ipv4_dns_configured"] or result["ipv6_dns_configured"])
    if topic == "hardware":
        assert result["memory_bytes"] > 0 and result["cpu"]
        for k in ("physical_cores", "logical_processors", "memory_slots", "memory_modules_installed"):
            if k in result:
                assert result[k] > 0
    if topic == "battery":
        for pack in result.get("batteries", [result]):
            if pack.get("battery_power_mw") is not None:
                assert -1_000_000 <= pack["battery_power_mw"] <= 1_000_000
            if "health_percent" in pack:
                assert pack["health_percent"] > 0
    if topic == "disk":
        assert result.get("volumes") or result.get("system_volume_bytes", 0) > 0
    if topic == "performance":
        assert result.get("available_memory_bytes") or result.get("used_memory_bytes_approx")
        assert result["gpu_provider"] in ("none", "nvidia-smi", "ioreg", "amdgpu")
        assert result["gpu_percent"] is None or 0 <= result["gpu_percent"] <= 100
        for key in ("gpu_temp_c", "cpu_temp_c"):
            assert result.get(key) is None or -50 <= result[key] <= 150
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
