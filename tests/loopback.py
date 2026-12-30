"""Exercise both native CLI roles on loopback, with isolated test files only."""
import json
import os
import re
import subprocess
import sys
import tempfile
from contextlib import ExitStack
from pathlib import Path

EXE = Path(sys.argv[1]).resolve()
WINDOWS = os.name == "nt"


def launch(stack, *args):
    proc = subprocess.Popen([EXE, *args], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    stack.callback(proc.wait)
    stack.callback(proc.kill)
    return proc


def until(proc, prefix):
    for line in proc.stderr:
        if line.startswith(prefix):
            return line.strip()
    raise AssertionError(f"Missing prompt {prefix!r}, exit {proc.wait()}")


def reply(proc, value):
    proc.stdin.write(value + b"\n")
    proc.stdin.flush()


def run(action, host_args, client_action, client_args, cancel=False):
    with ExitStack() as stack:
        host = launch(stack, action, "127.0.0.1:0", *host_args)
        addr = until(host, b"Waiting on ").split()[2].decode()
        assert addr.startswith("127.0.0.1:")
        client = launch(stack, client_action, addr, *client_args)
        code = until(host, b"Compare BOTH")
        assert code == until(client, b"Compare BOTH")
        assert re.search(rb"[A-F0-9]{4}(-[A-F0-9]{4}){4}$", code)
        for proc in (client, host):
            reply(proc, b"YES")
        if action == "maintain":
            for proc in (host, client):
                assert until(proc, b">>> ") == b">>> " + client_args[0].encode()
                word = until(proc, b"Type RUN").split(b" within")[0][5:]
                assert word in (b"RUN", b"RUN ADMIN")
                reply(proc, word)
            if cancel:
                assert client.stdout.readline().strip() == b"ready"
                reply(host, b"")
        # Keep stdin open during the single operation; EOF is a local revocation.
        data = client.stdout.read()
        a, b = client.wait(timeout=15), host.wait(timeout=15)
        if cancel:
            assert a and b
        else:
            assert (a, b) == (0, 0), (action, a, b)
        return data


with tempfile.TemporaryDirectory() as folder:
    source, dest, copy = [Path(folder) / n for n in ("sample", "transfer", "copy")]
    sample = os.urandom(131073)
    source.write_bytes(sample)
    run("accept", [dest], "upload", [source])
    run("offer", [dest], "download", [copy])
    assert sample == copy.read_bytes()
    report = json.loads(run("serve", [], "connect", ["--hours", "1"]))
    assert report["system"]["os"] and report["system"]["build"]
    assert "issues" in report and "events" in report
    assert run("maintain", [], "exec", ["echo ready"]).strip() == b"ready"
    sleep = "Start-Sleep 30" if WINDOWS else "sleep 30"
    run("maintain", [], "exec", ["echo ready; " + sleep], cancel=True)
    print("Loopback: file round trip, report, approved job and cancellation passed")
