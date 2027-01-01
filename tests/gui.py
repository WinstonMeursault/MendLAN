"""Check the local browser boundary without a desktop or external dependencies."""
import http.client
import json
from pathlib import Path
import subprocess
import sys
from urllib.parse import urlsplit

assets = Path(__file__).resolve().parents[1] / "src/attended/gui"
for asset in ["index.html", "app.js", "style.css"]:
    text = (assets / asset).read_text(encoding="utf-8").lower()
    assert not any(mark in text for mark in ("\u00b7", "&middot;", "&#183;", "&#xb7;")), asset

gui = subprocess.Popen([sys.argv[1], "gui", "--no-open"], stderr=subprocess.PIPE)
try:
    url = urlsplit(gui.stderr.readline().decode().split()[1])
    assert url.hostname == "127.0.0.1" and len(url.fragment) == 64

    def request(action, expected=200, **headers):
        conn = http.client.HTTPConnection(url.netloc, timeout=4)
        try:
            fields = {"Origin": "http://" + url.netloc, "Authorization": "Bearer " + url.fragment,
                      "X-MendLAN": json.dumps(action), "X-Session": "0"}
            fields.update(headers)
            conn.request("POST", "/api", headers=fields)
            result = conn.getresponse()
            assert result.status == expected, result.status
            if expected == 200:
                return json.load(result)
        finally:
            conn.close()

    state = {"action": "state"}
    for key in ["Host", "Origin", "Authorization"]:
        request(state, 403, **{key: "invalid"})
    request({"action": "exec"}, 400)
    assert request(state)["state"]["phase"] == "idle"
    start = dict(action="start", ip="127.0.0.1", minutes=1, announce=False)
    assert not request(dict(start, ip="0.0.0.0"))["ok"]
    assert not request(dict(start, minutes=121))["ok"]
    assert request(start)["state"]["phase"] == "waiting"
    assert not request({"action": "stop"})["ok"]
    stopped = request({"action": "stop"}, **{"X-Session": "1"})["state"]
    assert stopped["phase"] == "idle" and stopped["reason"] == "cancelled"
    assert request(state)["state"] == stopped
    current = {"X-Session": "1"}
    assert request({"action":"checkup"}, **current)["state"]["phase"] == "offline"
    current = {"X-Session":"2"}
    assert not request(start, **current)["ok"]
    assert not request({"action":"checkup"}, **current)["ok"]
    assert request({"action":"stop"}, **current)["state"]["phase"] == "idle"
    request({"action": "exit"})
    assert gui.wait(timeout=5) == 0
finally:
    gui.kill()
    gui.wait()
