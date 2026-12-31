"""Test announcements only on the loopback interface, without accepting any peer."""
import json
import socket
import subprocess
import sys

exe = sys.argv[1]


def discover(*options):
    result = subprocess.run([exe, "discover", "--interface", "127.0.0.1", "--seconds", "2", *options],
                            check=True, capture_output=True, timeout=6)
    return json.loads(result.stdout)


for action, flag in [("serve", []), ("host", ["--sessions"])]:
    host = subprocess.Popen([exe, action, "127.0.0.1:0", "--announce"],
                        stdin=subprocess.DEVNULL, stderr=subprocess.PIPE)
    try:
        addr = host.stderr.readline().split()[2].decode()
        assert addr.startswith("127.0.0.1:")
        assert discover(*flag).count(addr) == 1
        assert addr not in discover(*([] if flag else ["--sessions"]))
        with socket.create_connection(("127.0.0.1", int(addr.split(":")[1])), timeout=3):
            pass
        assert host.wait(timeout=5) != 0
        assert addr not in discover(*flag)
    finally:
        host.kill()
        host.wait()
    print("Discovery: one candidate, withdrawn on connection")
