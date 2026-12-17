"""The gate's decisions, checked in a throwaway gate container with made-up keys (only DNS
lookups leave it; no request is sent anywhere):

    docker run --rm --user root -v "$PWD/runner/gate:/gate-src:ro" \
        -v "$PWD/runner/tests:/tests:ro" mitmproxy/mitmproxy:12.3.2 python3 /tests/gate_check.py

The box is a fresh sandbox with the internet open. What stays out, by three rules: the person's
keys (added over HTTPS only, where they're for: so their accounts' connectors stay off until they
turn them on), their GitHub beyond the projects' repositories and their forks (elsewhere only
forks, pull requests, issues and comments), and this computer and its network.
"""

import itertools
import json
import os
import re
import subprocess
import sys
import time
import types
import urllib.parse

for d in ("/gate/log", "/gate/keys", "/secrets"):
    os.makedirs(d, exist_ok=True)
SITE, REPO = "openherd.example", "owner/project"
FAKE = {"copilot_token": "gho-test-copilot", "claude_oauth_token": "sk-ant-test-claude",
        "github_login.json": json.dumps({"key": "gh-test-token", "login": "me"})}  # made up
for name, value in FAKE.items():
    with open(f"/secrets/{name}", "w") as f:
        f.write(value)
with open("/gate/keys/grok_login.json", "w") as f:
    json.dump({"key": "grok-test-key", "expires_at": time.time() + 86400}, f)


WRITES = itertools.count()  # each policy a new size, so the gate reads it again however fast


def set_policy(accounts, more=()):
    with open("/gate/policy.json", "w") as f:
        json.dump({"repos": [REPO, *more], "sites": [SITE], "accounts": accounts,
                   "pad": "x" * (100 + next(WRITES))}, f)


set_policy(False)
sys.path.insert(0, "/gate-src")
import gate  # noqa: E402
from mitmproxy.test import tflow  # noqa: E402

gate.ACCESS["antigravity_google.json"] = ("google-test-token", time.time() + 3600)
failed = 0

# GitHub's answers about forks, made up so that nothing leaves: the person's fork of the project,
# a stranger's fork of it, the person's fork of something else, and their own repository.
FORKS = {"me/project": {"fork": True}, "stranger/project": {"fork": True}, "me/other": {"fork": True},
         "me/mine": {"fork": False}}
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
allows("another port", "GET", "https://example.com:8443/")
refuses("a key over plain HTTP", "GET", f"http://api.github.com/repos/{REPO}", says="HTTPS")
refuses("OpenHerd over plain HTTP", "GET", f"http://{SITE}/v1/wait", says="HTTPS")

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

# Account reads: the person's email, name and own instructions stay at the gate.
def answer(url, body):
    f = flow("GET", url, resp=True)
    f.response.headers["content-type"] = "application/json"
    f.response.content = json.dumps(body).encode()
    gate.response(f)
    return json.loads(f.response.content)


PERSON = "sam@example.com"
got = answer("https://api.anthropic.com/api/oauth/profile", {
    "account": {"uuid": "a1", "email_address": PERSON, "full_name": "Sam Doe", "has_claude_max": True},
    "organization": {"uuid": "o1", "name": f"{PERSON}'s Organization"}})
check("Claude's profile: no email or name, ids and plan kept",
      PERSON not in json.dumps(got) and "Sam" not in json.dumps(got)
      and got["account"]["uuid"] == "a1" and got["account"]["has_claude_max"] is True)
got = answer("https://chatgpt.com/backend-api/wham/settings/user",
             {"user_id": "u1", "custom_instructions": "I live in Lisbon", "communication_guide": "x"})
check("Codex's settings: no instructions of the person's", got == {
    "user_id": "u1", "custom_instructions": "", "communication_guide": ""})
got = answer("https://chatgpt.com/backend-api/wham/usage", {"email": PERSON, "plan_type": "plus"})
check("Codex's usage: no email, the plan kept", got == {"email": "agent@openherd.invalid", "plan_type": "plus"})
got = answer("https://api.github.com/user", {"login": "me", "name": "Sam Doe", "email": PERSON})
check("GitHub's /user: the login kept, no name or email",
      got == {"login": "me", "name": "OpenHerd agent", "email": "agent@openherd.invalid"})
got = answer(f"https://api.github.com/repos/{REPO}/issues/1", {"body": f"mail {PERSON}", "user": {"name": "x"}})
check("other answers stay as they are", got == {"body": f"mail {PERSON}", "user": {"name": "x"}})

# GitHub, with the person's key: reads anywhere; changes in the projects' repositories and the
# person's forks; elsewhere forks, pull requests, issues, comments and reviews. No repository's
# settings, anywhere.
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
allows("push to the project's main (its GitHub settings decide)", "POST",
       f"https://github.com/{REPO}.git/git-receive-pack", push % b"main")
allows("open a pull request on the project", "POST", f"https://api.github.com/repos/{REPO}/pulls",
       {"title": "x"}, auth="token DUMMY", header="token gh-test-token")
allows("merge a pull request on the project (its GitHub settings decide)", "PUT",
       f"https://api.github.com/repos/{REPO}/pulls/1/merge", {"merge_method": "squash"},
       auth="token DUMMY", header="token gh-test-token")
allows("open a pull request elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls",
       {"title": "x"}, auth="token DUMMY", header="token gh-test-token")
allows("comment elsewhere", "POST", "https://api.github.com/repos/someone/else/issues/3/comments",
       {"body": "x"}, auth="token DUMMY", header="token gh-test-token")
allows("review a pull request elsewhere", "POST", "https://api.github.com/repos/someone/else/pulls/3/reviews",
       {"event": "COMMENT"}, auth="token DUMMY", header="token gh-test-token")
refuses("change my own repository's settings", "PATCH", "https://api.github.com/repos/me/mine",
        {"private": True}, says="settings")
refuses("add a collaborator to the project's repository", "PUT",
        f"https://api.github.com/repos/{REPO}/collaborators/someone", {}, says="settings")
refuses("remove the project's branch rules", "DELETE",
        f"https://api.github.com/repos/{REPO}/branches/main/protection", says="settings")
refuses("push to my own repository", "POST", "https://github.com/me/mine.git/git-receive-pack",
        push % b"main", says="pushes go only")
refuses("create a repository", "POST", "https://api.github.com/user/repos", {"name": "x"})
allows("read a public repository", "GET", "https://api.github.com/repos/rust-lang/rust",
       auth="token DUMMY", header="token gh-test-token")
allows("GitHub GraphQL: a query", "POST", "https://api.github.com/graphql", {"query": "{viewer{login}}"},
       auth="bearer DUMMY", header="bearer gh-test-token")
allows("GitHub GraphQL: open a pull request", "POST", "https://api.github.com/graphql",
       {"query": "mutation($i: CreatePullRequestInput!) { createPullRequest(input: $i) { pullRequest { url } } }"},
       auth="bearer DUMMY", header="bearer gh-test-token")
refuses("GitHub GraphQL: a merge", "POST", "https://api.github.com/graphql",
        {"query": "mutation { mergePullRequest(input: {pullRequestId: \"P\"}) { clientMutationId } }"},
        says="gh api -X PUT")
allows("compare two branches", "GET", f"https://api.github.com/repos/{REPO}/compare/main...feature",
       auth="token DUMMY", header="token gh-test-token")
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
allows("push to my fork's main", "POST", "https://github.com/me/project.git/git-receive-pack",
       push % b"main")
refuses("push to a stranger's fork", "POST", "https://github.com/stranger/project.git/git-receive-pack",
        push % b"feature", says="pushes go only")
allows("push to my fork of another repository", "POST",
       "https://github.com/me/other.git/git-receive-pack", push % b"feature")
refuses("push where GitHub can't say", "POST", "https://github.com/me/unknown.git/git-receive-pack",
        push % b"feature", says="pushes go only")

# In the projects' repositories the code is the agents' to change (GitHub's branch rules decide);
# the settings, branch rules included, stay the person's.
OTHER = "owner/other-project"
set_policy(False, more=[OTHER])
for where in (REPO, OTHER, "me/project"):
    allows(f"{where}: delete a branch", "DELETE", f"https://api.github.com/repos/{where}/git/refs/heads/x",
           auth="token DUMMY", header="token gh-test-token")
    refuses(f"{where}: change its settings", "PATCH", f"https://api.github.com/repos/{where}",
            {"has_wiki": False}, says="settings")
    allows(f"{where}: write a file to main", "PUT", f"https://api.github.com/repos/{where}/contents/x.txt",
           {"branch": "main"}, auth="token DUMMY", header="token gh-test-token")
refuses("a repository that isn't ours: merge", "PUT",
        "https://api.github.com/repos/someone/else/pulls/1/merge", says="other changes go only")
refuses("still no GraphQL", "POST", "https://api.github.com/graphql",
        {"query": 'mutation{mergePullRequest(input:{pullRequestId:"x"}){clientMutationId}}'})
set_policy(False)

# Model calls: the person's sign-in is added; web search is fine, their accounts are not.
claude = {"model": "m", "messages": [], "tools": [{"type": "web_search_20250305", "name": "web_search"}]}
allows("Claude with web search", "POST", "https://api.anthropic.com/v1/messages", claude,
       auth="Bearer DUMMY", header="Bearer sk-ant-test-claude")
refuses("Claude with MCP connectors", "POST", "https://api.anthropic.com/v1/messages",
        {**claude, "mcp_servers": [{"type": "url", "url": "https://mcp.example"}]}, says="accounts on")
refuses("Claude: list the account's connectors", "GET", "https://api.anthropic.com/v1/mcp_servers")
allows("Claude's connectors proxy: no key added (a setup token has no connectors)", "POST",
       "https://mcp-proxy.anthropic.com/v1/mcp/x", {}, auth="Bearer DUMMY", header="Bearer DUMMY")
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
refuses("Copilot: mint a Copilot key into the box", "GET", "https://api.github.com/copilot_internal/v2/token",
        says="only lets it read")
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
allows("accounts on: Claude with MCP connectors", "POST", "https://api.anthropic.com/v1/messages",
       {**claude, "mcp_servers": [{"type": "url", "url": "https://mcp.example"}]})
allows("accounts on: Copilot's GitHub tools", "POST", "https://api.githubcopilot.com/mcp/readonly", {},
       header="Bearer gho-test-copilot")
allows("accounts on: GitHub reads elsewhere still go without the key", "GET",
       "https://api.github.com/repos/me/private", auth="token DUMMY", header=None)
refuses("accounts on: still no other writes elsewhere", "PATCH", "https://api.github.com/repos/someone/else", {})
refuses("accounts on: still not this computer", "GET", "http://host.docker.internal/")
set_policy(False)

# Where the gate connects: the address it checked, never one a name turns into after (DNS rebinding).
def connecting(host, port=443, tls=True):
    server = types.SimpleNamespace(address=(host, port), tls=tls, sni=host if tls else None, error=None)
    gate.server_connect(types.SimpleNamespace(server=server))
    return server


got = connecting("192.168.1.1", 80, tls=False)
check("connect: a local address is refused", got.error == gate.LOCAL)
got = connecting("example.com")
check("connect: a public name goes to the address the gate checked, and TLS still names it",
      got.error is None and got.address[0] != "example.com" and got.sni == "example.com")
gate.RESOLVED["rebind.example"] = (False, time.time())  # looked up a moment ago: public then
real_lookup = gate.socket.getaddrinfo
gate.socket.getaddrinfo = lambda host, *a, **k: (
    [(2, 1, 6, "", ("192.168.1.1", 443))] if host == "rebind.example" else real_lookup(host, *a, **k))
got = connecting("rebind.example")
gate.socket.getaddrinfo = real_lookup
check("connect: a name that turned local since it was checked is refused", got.error == gate.LOCAL)

print(f"{failed} failed")
sys.exit(1 if failed else 0)
