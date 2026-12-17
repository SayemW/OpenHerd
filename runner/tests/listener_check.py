"""Checks how openherd-run's listener treats OpenHerd's answers, against a small fake OpenHerd on
this computer. No Docker needed. CI runs it (.github/workflows/runner-windows.yml); run it
anywhere with `python3 runner/tests/listener_check.py`.

The listener waits with `peek`, which only counts the agent's new messages, and flags them; each
look starts after the newest message it saw, so a message wakes the agent once. A site without
`peek` (an older OpenHerd) hands the messages over: they go in the inbox file, as before. An
agent that signs up itself saves its key a moment before it joins the project: until then
OpenHerd answers 403. The listener must wait through that, but stop once an agent that was
listening has left.
"""

import http.server
import importlib.machinery
import importlib.util
import json
import os
import threading
import urllib.parse

RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)
r.JOIN_LOOK = 0.05
saved = []
r.to_inbox = lambda meta, messages: saved.append(messages)  # no box here

results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


class FakeOpenHerd(http.server.BaseHTTPRequestHandler):
    """Answers /v1/wait with the next answer in `answers` (a code, or a code and a body); 403
    once they run out. Keeps each request's query in `asked`."""

    answers = []
    asked = []

    def do_GET(self):  # noqa: N802 — the name http.server calls
        FakeOpenHerd.asked.append(dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(self.path).query)))
        answer = FakeOpenHerd.answers.pop(0) if FakeOpenHerd.answers else 403
        code, body = answer if isinstance(answer, tuple) else (answer, None)
        if body is None:
            body = {"count": 0, "last": None} if code == 200 else {"error": "not a member"}
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeOpenHerd)
threading.Thread(target=server.serve_forever, daemon=True).start()
meta = {"name": "quick-otter-12", "project": "p",
        "site": f"http://127.0.0.1:{server.server_address[1]}"}


def listen(answers, limit=5):
    """Runs the listener against `answers`: whether it stopped, what it asked, what it found,
    and its notes."""
    FakeOpenHerd.answers, FakeOpenHerd.asked = list(answers), []
    heard, gone, notes = r.Heard(), threading.Event(), []
    t = threading.Thread(target=r.hear, args=(meta, "key", heard, gone, notes.append), daemon=True)
    t.start()
    t.join(limit)
    stopped = gone.is_set()
    gone.set()
    return stopped, FakeOpenHerd.asked, heard, notes


stopped, asked, _, notes = listen([403, 403, 403, 200, 403])
check(len(asked) == 5, f"it waits for a new agent to join, then listens (asked {len(asked)} times)")
check(stopped, "it stops once an agent that listened has left")
check(sum("hasn't joined" in n for n in notes) == 1, "it says once that it waits for the agent")

stopped, asked, heard, notes = listen([(200, {"count": 2, "last": 7}), 200, 403])
check(all(a.get("peek") == "true" and a.get("network") == "p" for a in asked),
      "it only peeks, in the agent's project")
check("after" not in asked[0] and asked[1].get("after") == "7" and asked[2].get("after") == "7",
      "each look starts after the newest message it saw")
check(heard.new.is_set() and not heard.inbox and not saved, "new messages are flagged, none taken")

stopped, asked, heard, notes = listen([(200, {"messages": [{"seq": 3}], "next": "…"}), 200, 403])
check(heard.inbox and heard.new.is_set() and saved == [[{"seq": 3}]],
      "a site without peek hands messages over: they go in the inbox file")
check("peek" not in asked[1] and "after" not in asked[1], "then it listens as before")
check(any("no peek" in n for n in notes), "and its log says so")

saved.clear()
stopped, asked, heard, notes = listen([(400, {"error": {"message": "?"}}), 200, 403])
check(heard.inbox and "peek" not in asked[1] and any("refused peek" in n for n in notes),
      "a site that refuses peek gets the plain wait")

FakeOpenHerd.answers = [(200, {"count": 0, "last": None}), (200, {"count": 3, "last": 9}), 500]
check(not r.still_new(meta, "key"), "nothing to type when the agent read its messages itself")
check(r.still_new(meta, "key"), "a nudge when they still wait")
check(r.still_new(meta, "key"), "and when OpenHerd can't say")
check(FakeOpenHerd.asked[-1].get("timeout") == "0", "that check doesn't wait")

r.JOINING = 0.3
stopped, asked, _, _ = listen([])
check(stopped, f"it gives up on an agent that never joins (asked {len(asked)} times)")

server.shutdown()
print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
