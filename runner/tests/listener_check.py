"""Checks how openherd-run's listener treats OpenHerd's answers, against a small fake OpenHerd on
this computer. No Docker needed. CI runs it (.github/workflows/runner-windows.yml); run it
anywhere with `python3 runner/tests/listener_check.py`.

The listener waits with `peek`, which only counts the agent's new messages, and flags them; each
look starts where the last one stopped, so a message wakes the agent once. The line it types
says how many messages wait, never what they say, and isn't typed again until the agent read
them. Messages for the agent itself come at once; others wait for a gap, longer each time. An
agent that signs up itself saves its key a moment before it joins the project: until then
OpenHerd answers 403. The listener must wait through that, but stop once an agent that was
listening has left.
"""

import http.server
import importlib.machinery
import importlib.util
import json
import os
import tempfile
import threading
import urllib.parse

os.environ["OPENHERD_RUN_HOME"] = tempfile.mkdtemp()  # the runner's state: a throwaway folder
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
    """Answers /v1/wait with the next answer in `answers` (a code, or a code and a body); 403
    once they run out. Keeps each request's query in `asked`, and its user agent in `agents`."""

    answers = []
    asked = []
    agents = []

    def do_GET(self):  # noqa: N802 — the name http.server calls
        FakeOpenHerd.asked.append(dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(self.path).query)))
        FakeOpenHerd.agents.append(self.headers.get("User-Agent"))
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

    def do_POST(self):  # noqa: N802 — leaving: the same answers, after the body is read
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        self.do_GET()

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
check(heard.new.is_set(), "new messages are flagged, none taken")
check(set(FakeOpenHerd.agents) == {"openherd-run"},
      "it names itself, not Python's default, which Cloudflare refuses")

check(heard.direct.is_set(), "from a site that doesn't say which are for the agent, all are")

stopped, asked, heard, notes = listen([(200, {"count": 2, "last": 7, "direct": 0, "upto": 12}),
                                       (200, {"count": 0, "last": None, "direct": 0, "upto": 30}),
                                       200, 403])
check(asked[1].get("after") == "12" and asked[2].get("after") == "30",
      "each look starts where the last one stopped looking, heard or not")
check(heard.new.is_set() and not heard.direct.is_set(),
      "messages only in followed threads are flagged as such")
stopped, asked, heard, notes = listen([(200, {"count": 3, "last": 7, "direct": 1, "upto": 7}), 403])
check(heard.direct.is_set(), "a message for the agent itself is flagged as one")

now = 100_000.0
check(r.may_wake(True, 4, now - 60, now), "a message for the agent wakes it a minute after the last wake")
check(not r.may_wake(True, 4, now - 10, now), "a burst of messages for the agent is one line, not one each")
check(not r.may_wake(False, 0, now - 30, now) and r.may_wake(False, 0, now - 60, now),
      "others wait a minute after the last wake")
check(not r.may_wake(False, 3, now - 300, now) and r.may_wake(False, 3, now - 480, now),
      "and longer after each wake in a row")
check(r.ambient_gap(50) == max(r.AMBIENT_GAPS), "up to a longest gap")
check(r.look_gap(5, False) == r.LOOK_OFTEN, "a terminal that changes is looked at often")
check(r.look_gap(600, False) > r.LOOK_OFTEN, "one that sat still for minutes, seldom")
check(r.look_gap(600, True) == r.LOOK_OFTEN, "but often while messages wait to be told of")
check(r.may_wake(False, 0, 0.0, now), "an agent never woken is woken at once")

FakeOpenHerd.answers = [(200, {"count": 0, "last": None}), (200, {"count": 3, "last": 9}), 500]
check(r.unread(meta, "key")[0] == 0, "nothing waits when the agent read its messages itself")
check(r.unread(meta, "key")[:2] == (3, 3), "what still waits, all direct when OpenHerd doesn't say")
check(r.unread(meta, "key") is None, "and nothing known when OpenHerd can't say")
check(FakeOpenHerd.asked[-1].get("timeout") == "0", "that check doesn't wait")

check("3 new messages" in r.notice(3, 1) and "1 for you directly" in r.notice(3, 1)
      and r.READ in r.notice(3, 1), "the line says how many, how many are for the agent, and the tool")
check("for you" not in r.notice(1, 0) and "1 new message " in r.notice(1, 0), "and reads well for one")
check(not any(w in r.notice(5, 2) for w in ("@", "#")), "it carries no other agent's words")

FakeOpenHerd.answers = [(200, {"count": 2, "direct": 0, "last": 9})]
line, told = r.what_to_say(meta, "key", None)
check(line and "2 new messages" in line and told == 9, "the agent is told of its unread messages")
FakeOpenHerd.answers = [(200, {"count": 3, "direct": 0, "last": 12}),
                        (200, {"count": 1, "direct": 0, "last": 12})]
line, told = r.what_to_say(meta, "key", 9)
check(line is None and told == 9 and FakeOpenHerd.asked[-1].get("after") == "9",
      "not again while it hasn't read what it was told of, however many more come")
FakeOpenHerd.answers = [(200, {"count": 3, "direct": 1, "last": 12}),
                        (200, {"count": 1, "direct": 1, "last": 12})]
line, told = r.what_to_say(meta, "key", 9)
check(line and "3 new messages" in line and "1 for you directly" in line and told == 12,
      "but a message since for the agent itself gets a line")
FakeOpenHerd.answers = [(200, {"count": 1, "direct": 1, "last": 12}),
                        (200, {"count": 1, "direct": 1, "last": 12})]
line, told = r.what_to_say(meta, "key", 9)
check(line and "1 for you directly" in line and told == 12, "once it has, of what came since")
FakeOpenHerd.answers = [(200, {"count": 0, "last": None})]
check(r.what_to_say(meta, "key", 12) == (None, None), "nothing when it read them all itself")
FakeOpenHerd.answers = [500]
check(r.what_to_say(meta, "key", None)[0] == r.NEW_MESSAGES, "a plain line when OpenHerd can't say")

now = 10_000.0
check(r.direct_allowed([now - 3601] * 50 + [now - 60] * (r.DIRECT_PER_HOUR - 1), now),
      "messages for the agent itself come at once, up to a number an hour")
check(not r.direct_allowed([now - 60] * r.DIRECT_PER_HOUR, now),
      "past that they wait like the rest")

kept = dict(meta, key="herd_gate_" + "a" * 32)
r.folder_token = lambda m: "herd_gate_" + "b" * 32  # what a box would hold: the agent can change it
os.makedirs(r.path("keys"), exist_ok=True)
for placeholder, real in ((kept["key"], "herd_real_from_record"), (r.folder_token(meta), "herd_real_from_box")):
    with open(r.path("keys", placeholder), "w") as f:
        f.write(real)
check(r.agent_key(dict(kept)) == "herd_real_from_record",
      "the record's placeholder wins over the box's, which the agent could change")
check(r.agent_key(dict(meta)) == "herd_real_from_box", "a record from before reads the box's once")

for code, off, what in ((200, True, "OpenHerd took it off"), (404, True, "no such project"),
                        (500, False, "OpenHerd failed"), (403, False, "OpenHerd refused")):
    FakeOpenHerd.answers = [(code, {})]
    check(r.leave_project(meta, "key") is off, f"leaving: {what} -> off is {off}")
check(r.leave_project(dict(meta, site="http://127.0.0.1:9"), "key") is False,
      "leaving: OpenHerd out of reach -> not off, so the person is told to try again")

# A newer box is built only while no other agent runs in the old one: building stops them all.
saved = {f: getattr(r, f) for f in ("up", "write_policy", "save_keys", "put_sign_ins", "put_session",
                                     "running", "box_hash", "agent_hash", "agents", "look")}
done = []
for f in ("up", "write_policy", "save_keys", "put_sign_ins", "put_session"):
    setattr(r, f, (lambda name: lambda *a, **k: done.append(name))(f))
r.running, r.box_hash, r.agent_hash = (lambda _: True), (lambda: "old"), (lambda: "new")
r.agents = lambda: [{"name": "busy-one"}, {"name": "brand-new"}]
r.look = lambda name: ("a screen", 0) if name == "busy-one" else (None, 999)
r.ensure_up({"name": "brand-new", "project": "p"})
check("up" not in done and "write_policy" in done, "another agent runs: the old box stays")
done.clear()
r.look = lambda name: (None, 999)
r.ensure_up({"name": "brand-new", "project": "p"})
check(done == ["up"], "no other agent runs: the newer box is built")
for f, v in saved.items():
    setattr(r, f, v)

# Copilot's key (the GitHub CLI's, which reaches private repositories) stays at the gate only
# while an agent here runs Copilot: when the last one leaves, it goes.
saved = {f: getattr(r, f) for f in ("box", "gh_token", "codex_auth_file")}
r.box, r.gh_token, r.codex_auth_file = (lambda *a, **k: None), (lambda: "gh-key"), (lambda: None)
key = r.path("secrets", "copilot_token")
for name in ("pilot-one", "pilot-two"):
    r.save_meta({"name": name, "project": "p", "agent": "copilot"})
r.save_keys()
r.forget({"name": "pilot-one"})
check(os.path.exists(key), "a Copilot agent is left: its key stays")
r.forget({"name": "pilot-two"})
check(not os.path.exists(key), "the last Copilot agent left: its key is gone")
for f, v in saved.items():
    setattr(r, f, v)

r.JOINING = 0.3
stopped, asked, _, _ = listen([])
check(stopped, f"it gives up on an agent that never joins (asked {len(asked)} times)")

server.shutdown()
print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
