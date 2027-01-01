"""Offline checkup with no host, peer, browser or external service."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

exe = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    path = root / "离线 体检.jsonl"

    def run(*args, data=None):
        return subprocess.run([exe, *args], input=data, capture_output=True, cwd=root, timeout=320)

    proc = run("checkup", "--export", path)
    assert proc.returncode == 0, proc.stderr
    raw = path.read_bytes()
    assert proc.stdout == raw and raw.endswith(b"\n")
    assert not run("checkup", "--export", path).returncode == 0 and path.read_bytes() == raw
    assert run("checkup", "--export", "../outside.jsonl").returncode != 0
    rows = [json.loads(line) for line in raw.splitlines()]
    assert len(rows) == 9 and all(r["bundle_version"] == 1 for r in rows)
    for key in ["message", "command", "stdout", "stderr", "path", "serial", "serial_number", "hostname", "username"]:
        assert ('"' + key + '"').encode() not in raw.lower()
    summary = run("report", path, "--format", "summary")
    assert len(json.loads(summary.stdout)["records"]) == 9
    assert "维修报告" in run("report", "-", data=raw).stdout.decode()
    for bad in [raw[:-1], raw.split(b"\n", 1)[1], raw.replace(b'"bundle_version":1', b'"bundle_version":9'),
                raw.replace(b'"result":', b'"path":"../oops","result":', 1), b"x" * (8*1024*1024+1)]:
        out = run("report", "-", data=bad)
        assert out.returncode != 0 and not out.stdout
    assert list(root.iterdir()) == [path]
print("Offline preview, export, import and invalid bundles passed")
