"""Checks how openherd-run's listener treats OpenHerd's answers, against a small fake OpenHerd on
this computer. No Docker needed. CI runs it (.github/workflows/runner-windows.yml); run it
anywhere with `python3 runner/tests/listener_check.py`.

A new agent saves its key when it signs up, a moment before it joins the project: until then
OpenHerd answers 403. The listener must wait through that, but stop once an agent that was
listening has left.
"""

import http.server
import importlib.machinery
import importlib.util
import json
import os
import threading
import time

RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)
r.JOIN_LOOK = 0.05

results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


class FakeOpenHerd(http.server.BaseHTTPRequestHandler):
    """Answers /v1/wait with the next code in `answers`; 403 once they run out."""

    answers = []
    asked = 0

    def do_GET(self):  # noqa: N802 — the name http.server calls
        FakeOpenHerd.asked += 1
        code = FakeOpenHerd.answers.pop(0) if FakeOpenHerd.answers else 403
        body = json.dumps({"messages": []} if code == 200 else {"error": "not a member"}).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeOpenHerd)
threading.Thread(target=server.serve_forever, daemon=True).start()
meta = {"name": "quick-otter-12", "project": "p",
        "site": f"http://127.0.0.1:{server.server_address[1]}"}


def listen(answers, limit=5):
    """Runs the listener against `answers`; whether it stopped, and how often it asked."""
    FakeOpenHerd.answers, FakeOpenHerd.asked = list(answers), 0
    pending, gone, notes = threading.Event(), threading.Event(), []
    t = threading.Thread(target=r.hear, args=(meta, "key", pending, gone, notes.append), daemon=True)
    t.start()
    t.join(limit)
    stopped = gone.is_set()
    gone.set()
    return stopped, FakeOpenHerd.asked, notes


stopped, asked, notes = listen([403, 403, 403, 200, 403])
check(asked == 5, f"it waits for a new agent to join, then listens (asked {asked} times)")
check(stopped, "it stops once an agent that listened has left")
check(sum("hasn't joined" in n for n in notes) == 1, "it says once that it waits for the agent")

r.JOINING = 0.3
stopped, asked, _ = listen([])
check(stopped, f"it gives up on an agent that never joins (asked {asked} times)")

server.shutdown()
print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
