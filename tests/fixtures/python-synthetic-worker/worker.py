import json
import os
import platform
import subprocess
import sys
import time

for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    req = json.loads(line)
    req_id = req.get("requestId", "")
    op = req.get("op", "")

    if op == "identify":
        print(
            json.dumps(
                {
                    "protocolVersion": "1.0",
                    "requestId": req_id,
                    "ok": True,
                    "runtime": "python",
                    "version": sys.version.split()[0],
                    "arch": platform.machine(),
                    "pid": os.getpid(),
                }
            ),
            flush=True,
        )
    elif op == "execute":
        print("stderr-bounded-diagnostic", file=sys.stderr, flush=True)
        print(
            json.dumps(
                {
                    "protocolVersion": "1.0",
                    "requestId": req_id,
                    "ok": True,
                    "result": "synthetic-python-ok",
                }
            ),
            flush=True,
        )
    elif op == "fail":
        print(
            json.dumps(
                {
                    "protocolVersion": "1.0",
                    "requestId": req_id,
                    "ok": False,
                    "errorCode": "CONTROLLED_FAILURE",
                    "errorMessage": "Synthetic Python worker controlled failure.",
                }
            ),
            flush=True,
        )
    elif op == "malformed":
        print("{not-valid-json", flush=True)
    elif op == "oversized":
        print('{"ok":true,"pad":"' + ("x" * 150000) + '"}', flush=True)
    elif op == "sleep":
        dur_ms = int(req.get("durationMs", 10000))
        time.sleep(dur_ms / 1000.0)
        print(json.dumps({"protocolVersion": "1.0", "requestId": req_id, "ok": True}), flush=True)
    elif op == "spawnDescendant":
        child = subprocess.Popen(
            [sys.executable, "-c", "import time; time.sleep(60)"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        print(
            json.dumps(
                {
                    "protocolVersion": "1.0",
                    "requestId": req_id,
                    "ok": True,
                    "childPid": child.pid,
                    "descendantPid": child.pid,
                }
            ),
            flush=True,
        )
        time.sleep(60)
