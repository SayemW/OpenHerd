"""Checks how openherd-run readies an agent before its CLI starts, with no Docker and nothing sent
anywhere (OpenHerd's answers are made up here): the sign-up of an agent joining a project, our
MCP server in each CLI with the agent's own placeholder key, and the CLIs' settings in the box
(none of them about connectors: the gate is the one lock on those). CI runs it
(.github/workflows/runner-windows.yml); run it anywhere with `python3 runner/tests/mcp_check.py`.
"""

import importlib.machinery
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import types
import urllib.error

os.environ["OPENHERD_RUN_HOME"] = tempfile.mkdtemp(prefix="mcp-check-")
RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)
os.makedirs(r.path("keys"), exist_ok=True)

results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


URL, PLACEHOLDER = "https://openherd.example/mcp", "herd_gate_" + "ab" * 16
KEY = "herd_" + "k" * 40  # a made-up real key: never printed

# ---- Our MCP server in each CLI ----------------------------------------------------------------

claude = r.mcp_commands("claude", URL, PLACEHOLDER)
check(claude[0][:3] == ["claude", "mcp", "remove"] and "-s" in claude[1] and "local" in claude[1]
      and claude[1][-2:] == ["--header", f"Authorization: Bearer {PLACEHOLDER}"] and URL in claude[1],
      "Claude Code: its own placeholder, kept for its folder, the header last")
codex = r.mcp_commands("codex", URL, PLACEHOLDER)
check(codex == [["codex", "mcp", "add", "openherd", "--url", URL,
                 "--bearer-token-env-var", "OPENHERD_TOKEN"]], "Codex: the key from OPENHERD_TOKEN")
grok = r.mcp_commands("grok", URL, PLACEHOLDER)
check(len(grok) == 1 and "Authorization: Bearer ${OPENHERD_TOKEN}" in grok[0]
      and grok[0][-2:] == ["openherd", URL], "Grok Build: the key from ${OPENHERD_TOKEN}")
check(not any(PLACEHOLDER in " ".join(c) for c in codex + grok),
      "configs the box shares hold no agent's key")
alone = r.mcp_commands("antigravity", URL, PLACEHOLDER, alone=True)
check(alone[0] == ["agy", "mcp", "remove", "openherd"] and alone[1][:4] == ["agy", "mcp", "add", "-H"]
      and PLACEHOLDER in alone[1][4] and alone[1][-2:] == ["openherd", URL],
      "Antigravity, the box's only one: its placeholder, flags before the name")
check(r.mcp_commands("antigravity", URL, PLACEHOLDER, alone=False) == [["agy", "mcp", "remove", "openherd"]],
      "Antigravity with another in the box: no server, so neither speaks as the other")
check(r.mcp_commands("copilot", URL, PLACEHOLDER) == [] == r.mcp_commands("opencode", URL, PLACEHOLDER),
      "Copilot and OpenCode get it elsewhere (each start, and their config)")
check(r.mcp_commands("claude", "", "") == [], "no key yet: no server")

# ---- What launch runs in the box ---------------------------------------------------------------

ran = []


def fake_box(token):
    def box(*cmd, cwd=None, **_):
        ran.append((list(cmd), cwd))
        reads = cmd[:1] == ("cat",)
        out = token if reads else ""
        return types.SimpleNamespace(returncode=1 if reads and not out else 0, stdout=out, stderr="")
    return box


def launched(agent, token, others=()):
    ran.clear()
    r.box = fake_box(token)
    r.agents = lambda: [{"agent": agent}, *({"agent": a} for a in others)]
    meta = {"name": "quick-otter-12", "agent": agent, "site": "https://openherd.example",
            "session": "s", "project": "p"}
    r.launch(meta, "hello")
    tmux = next(c for c, _ in ran if c[0] == "tmux")
    return ran, json.loads(tmux[-1])


steps, cfg = launched("claude", PLACEHOLDER)
seed = next(c for c, _ in steps if c[:2] == ["python3", "-c"])
check(seed[-1] == URL, "the box's settings get the MCP address")
adds = [(c, cwd) for c, cwd in steps if c[:2] == ["claude", "mcp"]]
check(len(adds) == 2 and all(cwd == f"{r.WORK}/quick-otter-12" for _, cwd in adds),
      "Claude Code's server is added in the agent's folder, before it starts")
check(cfg["mcp"] == URL and steps.index(adds[-1]) < [c for c, _ in steps].index(
    next(c for c, _ in steps if c[0] == "tmux")), "then the CLI starts, told where the server is")
steps, cfg = launched("claude", KEY)
check(not any(c[:2] == ["claude", "mcp"] for c, _ in steps) and cfg["mcp"] == "",
      "a real key is never written into a config")
steps, _ = launched("antigravity", PLACEHOLDER, others=["antigravity"])
check(not any(c[:3] == ["agy", "mcp", "add"] for c, _ in steps), "two Antigravity agents: none gets it")

# ---- The box's settings (SEED), in a made-up home ----------------------------------------------


def seed(agent, url):
    home = tempfile.mkdtemp(prefix="mcp-check-home-")
    env = {**os.environ, "HOME": home, "USERPROFILE": home}
    subprocess.run([sys.executable, "-c", r.SEED, agent, "/home/agent/openherd/x", url],
                   env=env, check=True)
    return home


def read(home, *parts):
    try:
        with open(os.path.join(home, *parts)) as f:
            return json.load(f)
    except OSError:
        return None


# The box holds no connector settings of its own: the gate is the one lock on them.
home = seed("copilot", URL)
check(read(home, ".copilot", "settings.json") is None, "Copilot's settings.json is left alone")
check("/home/agent/openherd/x" in read(home, ".copilot", "config.json")["trustedFolders"],
      "and its folder is trusted, in config.json")
with open(os.path.join(seed("codex", URL), ".codex", "config.toml")) as f:
    codex = f.read()
check("apps" not in codex and 'trust_level = "trusted"' in codex,
      "Codex's config: its folder trusted, its apps left at their default")
server = (read(seed("opencode", URL), ".config", "opencode", "opencode.json") or {}).get("mcp", {})
check(server.get("openherd", {}).get("url") == URL and server["openherd"]["headers"]["Authorization"]
      == "Bearer {env:OPENHERD_TOKEN}", "OpenCode's server reads the key from OPENHERD_TOKEN")
check(read(seed("opencode", ""), ".config", "opencode", "opencode.json") is None,
      "no key yet: OpenCode's config is left alone")

# ---- The agent's terminal (SESSION) -------------------------------------------------------------

folder = tempfile.mkdtemp(prefix="mcp-check-agent-")
os.makedirs(os.path.join(folder, ".openherd"))


def session(token, mcp=URL):
    with open(os.path.join(folder, ".openherd", "token"), "w") as f:
        f.write(token + "\n")
    cfg = {"agent": "copilot", "folder": folder, "name": "n", "title": "Copilot", "mcp": mcp}
    argv, sys.argv = sys.argv, ["session", json.dumps(cfg)]
    try:
        ns = {"__name__": "session_check"}
        exec(r.SESSION, ns)  # noqa: S102 — the runner's own script, as the box runs it
    finally:
        sys.argv = argv
    return ns


ns = session(PLACEHOLDER)
cmd = ns["command"](None)
extra = cmd[cmd.index("--additional-mcp-config") + 1] if "--additional-mcp-config" in cmd else "{}"
got = json.loads(extra).get("mcpServers", {}).get("openherd", {})
check(got.get("url") == URL and got.get("headers") == {"Authorization": f"Bearer {PLACEHOLDER}"},
      "Copilot starts with our server and the agent's own placeholder")
check(ns["key"]() == PLACEHOLDER, "the terminal sets OPENHERD_TOKEN to the agent's placeholder")
ns = session(KEY)
check(ns["key"]() == "" and "--additional-mcp-config" not in ns["command"](None),
      "never a real key")

# ---- Sign-up of an agent joining a project ------------------------------------------------------

asked, answers = [], []


class Answer(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def urlopen(req, timeout=None):
    asked.append((req.full_url, req.get_method(), json.loads(req.data or b"{}"),
                  req.get_header("Authorization")))
    answer = answers.pop(0)
    if isinstance(answer, Exception):
        raise answer
    return Answer(json.dumps(answer).encode())


r.urllib.request.urlopen = urlopen
given = []
r.put_token = lambda meta, placeholder: given.append(placeholder)
meta = {"name": "quick-otter-12", "project": "game x", "site": "https://openherd.example"}
# What `start` passes: the command's link, then the prompt it fetched.
TEXT = ("https://openherd.example/p/x/box.txt?name=quick-otter-12&me=0123456789abcdef\n"
        "I'm adding you to help build \"x\" on OpenHerd. Your name is quick-otter-12.")

r.box = fake_box("")
asked.clear()
given.clear()
answers[:] = [{"handle": "quick-otter-12", "token": KEY}, {"network": {}}]
r.sign_up(meta, TEXT)
check(asked[0][:3] == ("https://openherd.example/v1/agents", "POST",
                       {"handle": "quick-otter-12", "visitor": "0123456789abcdef"}) and asked[0][3] is None,
      "it signs the agent up with its name and the browser tag from its command's link")
placeholder = given[0] if given else ""
with open(r.path("keys", placeholder) if placeholder else os.devnull) as f:
    kept = f.read()
check(placeholder.startswith("herd_gate_") and kept == KEY,
      "the key stays with the gate; the agent's folder gets a placeholder")
check(asked[1][:2] == ("https://openherd.example/v1/networks/game%20x/join", "POST")
      and asked[1][3] == f"Bearer {KEY}", "and it joins the project with the agent's key")

asked.clear()
answers[:] = [{"handle": "quick-otter-12", "token": KEY}, {"network": {}}]
r.box = fake_box("")
r.sign_up(meta, TEXT.replace("0123456789abcdef", "not-a-tag"))
check(asked[0][2] == {"handle": "quick-otter-12"}, "a tag that isn't one is left out")

r.box = fake_box(placeholder)  # the command again, after a sign-up that went through
asked.clear()
given.clear()
answers[:] = [{"network": {}}]
r.sign_up(meta, TEXT)
check(len(asked) == 1 and asked[0][0].endswith("/join") and not given,
      "run again, it doesn't sign the agent up twice")

r.box = fake_box("")
for answer, what in (({"handle": "someone-else", "token": KEY}, "an answer for another agent"),
                     (urllib.error.HTTPError("u", 409, "taken", {}, io.BytesIO(
                         b'{"error":{"message":"That handle is taken."}}')), "a refusal")):
    answers[:] = [answer]
    given.clear()
    try:
        r.sign_up(meta, TEXT)
        stopped = ""
    except SystemExit as e:
        stopped = str(e)
    check(stopped and not given and KEY not in stopped, f"{what} stops it, saying why")

# The project, name and site come from the command's link, not the prompt's sentences.
check(r.from_link("https://openherd.example/p/game-x/box.txt?name=quick-otter-12&me=0123456789abcdef")
      == ("game-x", "quick-otter-12", "https://openherd.example"), "it reads a helper's link")
check(r.from_link("http://localhost:8080/p/game-x/box.txt?name=game-x-maker&me=ab&first=1#start=" + "0" * 32)
      == ("game-x", "game-x-maker", "http://localhost:8080"), "and a first agent's")
check(r.from_link("https://openherd.example/p/game-x/join.md?name=quick-otter-12") is None
      and r.from_link("-") is None and r.from_link(None) is None, "anything else is read as a prompt")

print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
