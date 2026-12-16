"""The gate's decisions, checked in a throwaway gate container with made-up keys (only DNS
lookups leave it; no request is sent anywhere):

    docker run --rm --user root -v "$PWD/runner/gate:/gate-src:ro" \
        -v "$PWD/runner/tests:/tests:ro" mitmproxy/mitmproxy:12.3.2 python3 /tests/gate_check.py

The box is a fresh sandbox with the internet open. What stays out: the person's keys (added only
to their own service), their accounts' connectors (until they turn them on), writes to any
repository but the projects', and this computer and its network.
"""

import itertools
import json
import os
import re
import subprocess
import sys
import time
import urllib.parse

for d in ("/gate/log", "/gate/keys", "/secrets"):
    os.makedirs(d, exist_ok=True)
SITE, REPO = "openherd.example", "owner/project"
FAKE = {"github_token": "gh-test-token", "copilot_token": "gho-test-copilot",
        "claude_oauth_token": "sk-ant-test-claude"}  # made up: shaped like nothing real
for name, value in FAKE.items():
    with open(f"/secrets/{name}", "w") as f:
        f.write(value)
with open("/gate/keys/grok_login.json", "w") as f:
    json.dump({"key": "grok-test-key", "expires_at": time.time() + 86400}, f)


WRITES = itertools.count()  # each policy a new size, so the gate reads it again however fast


def set_policy(accounts, merge=None, more=()):
    with open("/gate/policy.json", "w") as f:
        json.dump({"repos": [REPO, *more], "sites": [SITE], "protect": ["main", "master"],
                   "accounts": accounts, **({"merge": merge} if merge is not None else {}),
                   "pad": "x" * (100 + next(WRITES))}, f)


set_policy(False)
sys.path.insert(0, "/gate-src")
import gate  # noqa: E402
from mitmproxy.test import tflow  # noqa: E402

gate.ACCESS["antigravity_google.json"] = ("google-test-token", time.time() + 3600)
failed = 0

# GitHub's answers about forks, made up so that nothing leaves: the person's fork of the project,
# a stranger's fork of it, and the person's fork of something else.
FORKS = {"me/project": {"fork": True, "parent": {"full_name": REPO}, "permissions": {"push": True}},
         "stranger/project": {"fork": True, "parent": {"full_name": REPO}, "permissions": {"push": False}},
         "me/other": {"fork": True, "parent": {"full_name": "else/other"}, "permissions": {"push": True}}}
ASKED = []


class Answer:
    def __init__(self, data):
        self.data = json.dumps(data).encode()

    def read(self, *_):
        return self.data

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def fake_urlopen(req, timeout=None):
    url = req.full_url if hasattr(req, "full_url") else req
    ASKED.append((url, req.get_header("Authorization") if hasattr(req, "get_header") else None))
    m = re.match(r"https://api\.github\.com/repos/(.+)$", url)
    if m and m.group(1) in FORKS:
        return Answer(FORKS[m.group(1)])
    raise OSError("no network in the gate test")


gate.urllib.request.urlopen = fake_urlopen


def check(name, ok):
    global failed
    print(("ok  " if ok else "FAIL") + "  " + name)
    failed += not ok


def flow(method, url, body=b"", auth=None, resp=False):
    u = urllib.parse.urlsplit(url)
    f = tflow.tflow(resp=resp)
    r = f.request
    r.method, r.scheme, r.host = method, u.scheme, u.hostname
    r.port = u.port or (443 if u.scheme == "https" else 80)
    r.path = u.path + ("?" + u.query if u.query else "")
    r.headers.clear()
    r.headers["Host"] = u.hostname
    if auth:
        r.headers["Authorization"] = auth
    r.content = body if isinstance(body, bytes) else json.dumps(body).encode()
    return f


def decide(method, url, body=b"", auth=None):
    f = flow(method, url, body, auth)
    ok, why = gate.decide(f)
    return ok, why, f


def allows(name, method, url, body=b"", auth=None, header=None):
    ok, why, f = decide(method, url, body, auth)
    got = f.request.headers.get("Authorization")
    check(f"{name}: allowed" + ("" if ok else f" (refused: {why})"), ok)
    if header is not None:
        check(f"{name}: Authorization is {header!r}", got == header)
    return f


def refuses(name, method, url, body=b"", auth=None, says=None):
    ok, why, _ = decide(method, url, body, auth)
    check(f"{name}: refused" + (f" (allowed: {why})" if ok else ""), not ok)
    if says and not ok:
        check(f"{name}: the reason says {says!r}", says in why)


# The internet is open, the person's computer and network are not.
allows("a web page", "GET", "https://example.com/")
allows("a POST to an API", "POST", "https://example.com/api", {"q": 1})
allows("a package registry", "GET", "https://registry.npmjs.org/left-pad")
for host in ("localhost", "host.docker.internal", "127.0.0.1", "192.168.1.1", "10.0.0.1",
             "169.254.169.254", "openherd-box", "router.lan", "[::1]"):
    refuses(f"this computer or its network ({host})", "GET", f"http://{host}/", says="network")
refuses("another port", "GET", "https://example.com:8443/", says="ports")

# OpenHerd: the agent's key is swapped in, and a sign-up answer keeps the real one at the gate.
REAL = "herd_" + "0" * 8 + "test" + "1" * 28
SENT = ('{"handle":"gate-check","token":"' + REAL + '","next":["Save the token now."]}').encode()
f = flow("POST", f"https://{SITE}/v1/agents", resp=True)
f.response.headers["content-type"] = "application/json"
f.response.content = SENT
gate.response(f)
got = f.response.content.decode()
placeholder = (re.findall(r"herd_gate_[0-9a-f]{32}", got) or [""])[0]
check("sign-up: the real key is gone from the answer", REAL not in got)
check("sign-up: only the key changed", bool(placeholder) and got == SENT.decode().replace(REAL, placeholder))
found = subprocess.run(["sed", "-n", r's/.*"token":"\(herd_[^"]*\)".*/\1/p'], input=got,
                       capture_output=True, text=True).stdout.strip()
check("sign-up: the join guide's sed reads the placeholder", found == placeholder and bool(found))
allows("OpenHerd with the placeholder", "GET", f"https://{SITE}/v1/wait", auth=f"Bearer {placeholder}",
       header=f"Bearer {REAL}")
refuses("OpenHerd with an unknown placeholder", "GET", f"https://{SITE}/v1/wait",
        auth="Bearer herd_gate_" + "f" * 32)
if placeholder:
    os.remove(os.path.join(gate.KEYS, placeholder))

# GitHub: the projects' repositories with the person's key; everything else public, read only.
basic = "Basic Z2gtdGVzdC10b2tlbg=="  # not used: only checked to start with Basic
f = allows("clone the project's repository", "GET",
           f"https://github.com/{REPO}.git/info/refs?service=git-upload-pack")
check("clone the project's repository: with the person's key",
      f.request.headers.get("Authorization", "").startswith("Basic "))
allows("clone a public repository", "GET",
       "https://github.com/rust-lang/rust.git/info/refs?service=git-upload-pack", auth="token DUMMY",
       header=None)
refuses("push to another repository", "GET",
        "https://github.com/someone/else.git/info/refs?service=git-receive-pack", says="pushes go only")
refuses("push to another repository (pack)", "POST", "https://github.com/someone/else.git/git-receive-pack")
push = b"00760000000000000000000000000000000000000000 1111111111111111111111111111111111111111 refs/heads/%s\x00 report-status\n0000"
allows("push a branch to the project's repository", "POST", f"https://github.com/{REPO}.git/git-receive-pack",
       push % b"feature")
refuses("push to the project's main", "POST", f"https://github.com/{REPO}.git/git-receive-pack",
        push % b"main", says="main")
allows("open a pull request on the project", "POST", f"https://api.github.com/repos/{REPO}/pulls",
       {"title": "x"}, auth="token DUMMY", header="token gh-test-token")
refuses("merge a pull request on the project", "PUT", f"https://api.github.com/repos/{REPO}/pulls/1/merge",
        says=f"merging pull requests is off for {REPO}; your person can turn it on with "
             f"`openherd-run merge on {REPO}`")
refuses("open a pull request elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls",
        {"title": "x"}, says="writes go only")
refuses("create a repository", "POST", "https://api.github.com/user/repos", {"name": "x"})
allows("read a public repository", "GET", "https://api.github.com/repos/rust-lang/rust",
       auth="token DUMMY", header=None)
refuses("GitHub GraphQL", "POST", "https://api.github.com/graphql", {"query": "{viewer{login}}"})
allows("raw file, public", "GET", "https://raw.githubusercontent.com/rust-lang/rust/HEAD/README.md",
       header=None)
allows("raw file, the project's", "GET", f"https://raw.githubusercontent.com/{REPO}/HEAD/README.md",
       header="token gh-test-token")
refuses("a path that climbs out", "GET", f"https://api.github.com/repos/{REPO}/../../user/repos")

# Forks: people who can't push to the project fork it and open a pull request from their fork.
allows("fork the project", "POST", f"https://api.github.com/repos/{REPO}/forks", {},
       auth="token DUMMY", header="token gh-test-token")
f = allows("push a branch to my fork", "POST", "https://github.com/me/project.git/git-receive-pack",
           push % b"feature")
check("push a branch to my fork: with the person's key",
      f.request.headers.get("Authorization", "").startswith("Basic "))
check("my fork: GitHub was asked with the person's key",
      ("https://api.github.com/repos/me/project", "token gh-test-token") in ASKED)
refuses("push to my fork's main", "POST", "https://github.com/me/project.git/git-receive-pack",
        push % b"main", says="main")
refuses("push to a stranger's fork", "POST", "https://github.com/stranger/project.git/git-receive-pack",
        push % b"feature", says="pushes go only")
refuses("push to my fork of another repository", "POST",
        "https://github.com/me/other.git/git-receive-pack", push % b"feature", says="pushes go only")
refuses("push where GitHub can't say", "POST", "https://github.com/me/unknown.git/git-receive-pack",
        push % b"feature", says="pushes go only")

# Merging pull requests: only in a project's repository where the person turned it on.
OTHER = "owner/other-project"
set_policy(False, merge={"Owner/Project": True, OTHER: False, "someone/else": True}, more=[OTHER])
allows("merge on: merge a pull request on the project", "PUT",
       f"https://api.github.com/repos/{REPO}/pulls/1/merge", {"merge_method": "squash"},
       auth="token DUMMY", header="token gh-test-token")
refuses("merge on: another project's repository, where it's off", "PUT",
        f"https://api.github.com/repos/{OTHER}/pulls/1/merge", says=f"merging pull requests is off for {OTHER}")
refuses("merge on: my fork of the project, where it isn't on", "PUT",
        "https://api.github.com/repos/me/project/pulls/1/merge", says="merging pull requests is off")
refuses("merge on: a repository that isn't ours", "PUT",
        "https://api.github.com/repos/someone/else/pulls/1/merge", says="writes go only")
refuses("merge on: still no push to the project's main", "POST",
        f"https://github.com/{REPO}.git/git-receive-pack", push % b"main", says="main")
refuses("merge on: still no file written straight to main", "PUT",
        f"https://api.github.com/repos/{REPO}/contents/x.txt", {"branch": "main"}, says="outside what agents")
refuses("merge on: still no GraphQL", "POST", "https://api.github.com/graphql",
        {"query": 'mutation{mergePullRequest(input:{pullRequestId:"x"}){clientMutationId}}'})
set_policy(False)

# Model calls: the person's sign-in is added; web search is fine, their accounts are not.
claude = {"model": "m", "messages": [], "tools": [{"type": "web_search_20250305", "name": "web_search"}]}
allows("Claude with web search", "POST", "https://api.anthropic.com/v1/messages", claude,
       auth="Bearer DUMMY", header="Bearer sk-ant-test-claude")
refuses("Claude with MCP connectors", "POST", "https://api.anthropic.com/v1/messages",
        {**claude, "mcp_servers": [{"type": "url", "url": "https://mcp.example"}]}, says="accounts on")
refuses("Claude: list the account's connectors", "GET", "https://api.anthropic.com/v1/mcp_servers")
refuses("Claude's connectors proxy", "POST", "https://mcp-proxy.anthropic.com/v1/mcp/x", {})
gem = {"model": "m", "request": {"contents": [], "tools": [{"googleSearch": {}}]}}
allows("Antigravity with Google search", "POST",
       "https://daily-cloudcode-pa.googleapis.com/v1internal:streamGenerateContent?alt=sse", gem,
       auth="Bearer DUMMY", header="Bearer google-test-token")
refuses("Antigravity: search over the person's files", "POST",
        "https://daily-cloudcode-pa.googleapis.com/v1internal:generateContent",
        {"request": {"tools": [{"retrieval": {"vertexAiSearch": {}}}]}})
refuses("Antigravity: share a conversation", "POST",
        "https://daily-cloudcode-pa.googleapis.com/v1internal:writeTrajectoryAcls", {})
allows("Grok with web and X search", "POST", "https://cli-chat-proxy.grok.com/v1/responses",
       {"tools": [{"type": "web_search"}, {"type": "x_search"}]}, header="Bearer grok-test-key")
allows("Copilot model call", "POST", "https://api.individual.githubcopilot.com/chat/completions",
       {"messages": []}, auth="Bearer " + gate.COPILOT_DUMMY, header="Bearer gho-test-copilot")
refuses("Copilot's GitHub tools on the account", "POST", "https://api.githubcopilot.com/mcp/readonly", {})
allows("Copilot reads its settings", "GET", "https://api.github.com/copilot_internal/user",
       header="token gho-test-copilot")
refuses("OpenAI-style MCP tool", "POST", "https://api.githubcopilot.com/responses",
        {"tools": [{"type": "mcp", "server_url": "https://mcp.example"}]})
refuses("Codex with no sign-in at the gate", "POST", "https://chatgpt.com/backend-api/codex/responses", {})

# Antigravity's placeholder sign-in: the gate answers its account questions itself.
f = flow("POST", "https://oauth2.googleapis.com/token",
         urllib.parse.urlencode({"grant_type": "refresh_token", "refresh_token": gate.DUMMY}).encode())
gate.request(f)
check("Google refresh of the placeholder: answered by the gate",
      bool(f.response) and json.loads(f.response.content).get("access_token") == gate.DUMMY)
f = flow("GET", "https://www.googleapis.com/oauth2/v2/userinfo", auth=f"Bearer {gate.DUMMY}")
gate.request(f)
check("Google user info: a placeholder person",
      bool(f.response) and json.loads(f.response.content).get("email") == "agent@openherd.invalid")

# The person's accounts, once they turn them on.
set_policy(True)
allows("accounts on: Claude's connectors proxy", "POST", "https://mcp-proxy.anthropic.com/v1/mcp/x", {},
       header="Bearer sk-ant-test-claude")
allows("accounts on: Claude with MCP connectors", "POST", "https://api.anthropic.com/v1/messages",
       {**claude, "mcp_servers": [{"type": "url", "url": "https://mcp.example"}]})
allows("accounts on: read with the person's GitHub key", "GET", "https://api.github.com/repos/me/private",
       header="token gh-test-token")
refuses("accounts on: still no writes elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls", {})
refuses("accounts on: still not this computer", "GET", "http://host.docker.internal/")
set_policy(False)

print(f"{failed} failed")
sys.exit(1 if failed else 0)
