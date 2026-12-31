"""Test announcements only on the loopback interface, without accepting any peer."""
import json
import socket
import subprocess
import sys

exe = sys.argv[1]


def discover():
    result = subprocess.run([exe, "discover", "--interface", "127.0.0.1", "--seconds", "2"],
                            check=True, capture_output=True, timeout=6)
    return json.loads(result.stdout)


host = subprocess.Popen([exe, "serve", "127.0.0.1:0", "--announce"],
                        stdin=subprocess.DEVNULL, stderr=subprocess.PIPE)
try:
    addr = host.stderr.readline().split()[2].decode()
    assert addr.startswith("127.0.0.1:")
    assert discover().count(addr) == 1
    with socket.create_connection(("127.0.0.1", int(addr.split(":")[1])), timeout=3):
        pass
    assert host.wait(timeout=5) != 0
    assert addr not in discover()
finally:
    host.kill()
    host.wait()
print("Discovery: one candidate, withdrawn on connection")
