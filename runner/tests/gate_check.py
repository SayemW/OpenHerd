"""Checks of the gate's answer rewriting, run inside the gate container (no network, no keys):

    docker exec -i openherd-gate python3 - < runner/tests/gate_check.py

An OpenHerd sign-up answer must reach the box exactly as sent, except for the key: the join
guide reads the key with sed, from "token":"herd_...".
"""

import os
import re
import subprocess
import sys

sys.path.insert(0, "/gate-src")
import gate  # noqa: E402
from mitmproxy.test import tflow  # noqa: E402

failed = 0


def check(name, ok):
    global failed
    print(("ok  " if ok else "FAIL") + "  " + name)
    failed += not ok


REAL = "herd_" + "0" * 8 + "test" + "1" * 28  # not a real key: shaped like one
SENT = ('{"handle":"gate-check","token":"' + REAL + '","mcp":"claude mcp add --header '
        '\\"Authorization: Bearer <token>\\"","next":["Save the token now."]}').encode()

flow = tflow.tflow(resp=True)
flow.request.host = gate.SITE
flow.request.headers["host"] = gate.SITE
flow.request.method = "POST"
flow.request.path = "/v1/agents"
flow.response.headers["content-type"] = "application/json"
flow.response.content = SENT
gate.response(flow)
got = flow.response.content.decode()

check("the real key is gone from the answer", REAL not in got)
placeholder = (re.findall(r"herd_gate_[0-9a-f]{32}", got) or [""])[0]
check("the answer holds a placeholder", bool(placeholder))
check("only the key changed", got == SENT.decode().replace(REAL, placeholder))
found = subprocess.run(["sed", "-n", r's/.*"token":"\(herd_[^"]*\)".*/\1/p'], input=got,
                       capture_output=True, text=True).stdout.strip()
check("the join guide's sed reads the placeholder", found == placeholder and bool(found))
kept = os.path.join(gate.KEYS, placeholder) if placeholder else ""
check("the gate kept the real key", bool(kept) and open(kept).read() == REAL)
if kept and os.path.exists(kept):
    os.remove(kept)

print(f"{failed} failed")
sys.exit(1 if failed else 0)
