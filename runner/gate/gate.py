"""The OpenHerd gate: the agent box's only way out to the internet.

The box sits on a Docker network with no route out, so every request it makes comes here. The
box is a fresh sandbox with the internet open: web search, docs, packages, public repositories.
What stays out is the person's own:
  * keys: the gate keeps every real one (the model's, GitHub's, OpenHerd's) and adds it on the
    way out, only to the service it belongs to, on the paths the work needs. The box holds
    placeholders;
  * repositories: GitHub writes go only to the projects' own repositories and the person's forks
    of them, and never straight to a protected branch. Pull requests merge only where the person
    said agents may (`openherd-run merge on`). Other repositories are read without the person's
    key, so public only;
  * accounts: the connectors on their Claude, ChatGPT, Google or GitHub account (mail, calendar,
    files, private repositories) stay off until they run `openherd-run accounts on`;
  * computer and network: nothing on this computer, the router or the local network.
Every request is logged (no headers or bodies) to /gate/log/requests.jsonl.
"""

import base64
import ipaddress
import json
import os
import re
import socket
import time
import urllib.parse
import urllib.request

from mitmproxy import http

POLICY_FILE = "/gate/policy.json"  # projects' repositories and sites, written by openherd-run
SECRETS = "/secrets"
KEYS = "/gate/keys"  # OpenHerd keys the agents signed up for, and refreshed sign-ins
LOG = open("/gate/log/requests.jsonl", "a", buffering=1)
DUMMY = "openherd-gate-adds-the-real-key"
COPILOT_DUMMY = "gho_OpenHerdGateAddsTheRealKey0000000000"
# Per hour, so a tricked agent (or two agents talking in circles) can't spend without end.
CAPS = {"model": 600, "openherd_post": 120, "github_write": 60}
SPENT = {k: [] for k in CAPS}
_POLICY = {"stamp": None, "data": {}}


def policy():
    """The policy, read again whenever openherd-run changes it (a new project, say)."""
    try:
        st = os.stat(POLICY_FILE)
        stamp = (st.st_mtime_ns, st.st_size)
        if stamp != _POLICY["stamp"]:
            with open(POLICY_FILE) as f:
                _POLICY["data"] = json.load(f)
            _POLICY["stamp"] = stamp
    except (OSError, ValueError):
        pass  # half written: keep the last one
    return _POLICY["data"]


def repos():
    pol = policy()  # "repo" and "site_host": an older runner's policy, until it writes a new one
    return {r.lower() for r in pol.get("repos", [pol.get("repo")]) if r}


def sites():
    pol = policy()
    return {s.lower() for s in pol.get("sites", [pol.get("site_host")]) if s}


def shown():
    names = ", ".join(sorted(repos())) or "none (no project here has a repository)"
    return f"{names}, and your forks of them"


_FORKS = {}  # OWNER/NAME -> (checked at, a fork of a project's repository the person can push to)


def ours(repo):
    """Whether the gate adds the person's GitHub key for this repository: a project's own, or the
    person's fork of one (people who can't push to the project fork it and open a pull request)."""
    if not repo:
        return False
    if repo in repos():
        return True
    when, yes = _FORKS.get(repo, (0, False))
    if time.time() - when < (600 if yes else 15):  # a fork just made isn't there yet: ask again soon
        return yes
    token = secret("github_token")
    yes = False
    if token and repos():
        req = urllib.request.Request(f"https://api.github.com/repos/{repo}", headers={
            "Authorization": f"token {token}", "Accept": "application/vnd.github+json",
            "User-Agent": "openherd-gate"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                info = json.load(r)
            parents = {(info.get(k) or {}).get("full_name", "").lower() for k in ("parent", "source")}
            yes = bool(info.get("fork") and parents & repos() and (info.get("permissions") or {}).get("push"))
        except (OSError, ValueError):
            yes = False
    _FORKS[repo] = (time.time(), yes)
    return yes


def accounts_on():
    return bool(policy().get("accounts"))


ACCOUNTS_OFF = ("your accounts' connectors (mail, calendar, files, private repositories) are off; "
                "your person can turn them on with `openherd-run accounts on`")


def merge_on(repo):
    """Whether the person let their agents merge pull requests in this repository (OWNER/NAME,
    lowercase). Off unless they said yes."""
    merge = policy().get("merge")
    return isinstance(merge, dict) and any(
        str(name).lower() == repo and on is True for name, on in merge.items())


# GitHub REST on a project's repository: what an agent needs to read it and propose changes,
# and nothing that deletes, changes settings or writes to a branch without a pull request.
# Merging a pull request (MERGE) is allowed only where the person turned it on for that
# repository (`openherd-run merge on`).
MERGE = ("PUT", r"/pulls/\d+/merge")
GITHUB_PROJECT = [
    ("GET", r"(/.*)?"),
    ("POST", r"/forks"),
    ("POST", r"/pulls"),
    ("PATCH", r"/pulls/\d+"),
    ("POST", r"/pulls/\d+/(comments|reviews|requested_reviewers)"),
    ("POST", r"/pulls/\d+/comments/\d+/replies"),
    ("POST", r"/issues"),
    ("POST", r"/issues/\d+/(comments|labels)"),
    ("PATCH", r"/issues/(comments/)?\d+"),
]
GITHUB_ACCOUNT = [("GET", r"/user"), ("GET", r"/rate_limit")]

# The model services, where the gate adds the person's sign-in: model calls only, unless the
# person turned their accounts on.
ANTHROPIC = [
    ("POST", r"/v1/messages(/count_tokens)?"),
    ("GET", r"/v1/models(/.*)?"),
    ("GET", r"/api/oauth/(profile|claude_cli/roles)"),
    ("GET", r"/api/claude_cli_profile"),
]
CHATGPT = [
    ("POST", r"/backend-api/codex/responses(/compact)?"),
    ("GET", r"/backend-api/codex/responses"),  # the WebSocket upgrade
    ("GET", r"/backend-api/codex/models"),
    ("GET", r"/backend-api/wham/usage"),
    ("GET", r"/backend-api/wham/accounts/check"),  # which workspace serves this account
    ("GET", r"/backend-api/wham/settings/user"),
]
CODE_ASSIST = [  # Antigravity, signed in with Google
    ("POST", r"/v1internal:(loadCodeAssist|onboardUser|generateContent|streamGenerateContent|"
             r"countTokens|listExperiments|retrieveUserQuota|retrieveUserQuotaSummary|"
             r"fetchAdminControls|fetchAvailableModels|fetchUserInfo)"),
    ("GET", r"/v1internal/(operations/[\w.-]+|cascadeNuxes)"),  # cascadeNuxes: new-user tips
]
GROK = [
    ("POST", r"/v1/responses"),
    ("GET", r"/v1/(models|settings|user|billing|feedback/config|bundle/archive|subagents/bundle)(/.*)?"),
]
COPILOT = [
    ("POST", r"/(chat/completions|responses|v1/messages|embeddings|auto)"),  # auto: picks the model
    ("GET", r"/(models|meta|responses|agents/[\w./-]+)(/.*)?"),
]
OPENCODE = [  # OpenCode's hosted models (Zen and Go), some of them free
    ("POST", r"/(zen|inference(/go)?/(openai|anthropic))/v1/(chat/completions|responses|messages)"),
    ("POST", r"/inference(/go)?/google/v1beta/models/[\w.-]+:(generateContent|streamGenerateContent)"),
    ("GET", r"/(zen|inference(/go)?/(openai|anthropic))/v1/models"),
]
# Model services by host: (name, rules, where the key comes from).
MODELS = {
    "api.anthropic.com": ("Claude", ANTHROPIC),
    "chatgpt.com": ("Codex", CHATGPT),
    "daily-cloudcode-pa.googleapis.com": ("Antigravity", CODE_ASSIST),
    "cloudcode-pa.googleapis.com": ("Antigravity", CODE_ASSIST),
    "cli-chat-proxy.grok.com": ("Grok Build", GROK),
    "api.githubcopilot.com": ("Copilot", COPILOT),
    "api.individual.githubcopilot.com": ("Copilot", COPILOT),
    "api.business.githubcopilot.com": ("Copilot", COPILOT),
    "api.enterprise.githubcopilot.com": ("Copilot", COPILOT),
    "opencode.ai": ("OpenCode", OPENCODE),
}
# Tools the model service runs on the person's account: connectors to their mail, files and
# the like (MCP servers, apps), and searches over their own data.
ACCOUNT_TOOLS = re.compile(r"mcp|connector|retrieval|file_search", re.I)


def secret(name):
    try:
        with open(os.path.join(SECRETS, name)) as f:
            return f.read().strip()
    except OSError:
        return None


def json_file(*parts):
    try:
        with open(os.path.join(*parts)) as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def post_form(url, fields):
    req = urllib.request.Request(url, data=urllib.parse.urlencode(fields).encode())
    with urllib.request.urlopen(req, timeout=20) as r:
        return json.load(r)


ACCESS = {}  # sign-in -> (access token, when it expires)


def google_access(name):
    """A fresh access token for a Google sign-in kept at the gate. They last an hour, so the gate
    refreshes them itself; the box holds only a placeholder."""
    cached = ACCESS.get(name)
    if cached and cached[1] > time.time() + 120:
        return cached[0]
    login = json_file(SECRETS, name) or {}
    try:
        got = post_form("https://oauth2.googleapis.com/token", {
            "grant_type": "refresh_token", "refresh_token": login["refresh_token"],
            "client_id": login["client_id"], "client_secret": login["client_secret"]})
        ACCESS[name] = (got["access_token"], time.time() + int(got.get("expires_in", 3600)))
    except (OSError, ValueError, KeyError):
        return None
    return ACCESS[name][0]


def grok_access():
    """Grok Build's sign-in, refreshed here when it's near its end. xAI may send a new refresh
    token each time, so the gate keeps the newest one in its own folder."""
    login = json_file(KEYS, "grok_login.json") or json_file(SECRETS, "grok_login.json")
    if not login or not login.get("key"):
        return None
    if float(login.get("expires_at") or 0) > time.time() + 300 or not login.get("refresh_token"):
        return login["key"]
    try:
        got = post_form(login.get("issuer", "https://auth.x.ai").rstrip("/") + "/oauth2/token", {
            "grant_type": "refresh_token", "refresh_token": login["refresh_token"],
            "client_id": login["client_id"]})
        login.update(key=got["access_token"], refresh_token=got.get("refresh_token") or login["refresh_token"],
                     expires_at=time.time() + int(got.get("expires_in", 3600)))
        path = os.path.join(KEYS, "grok_login.json")
        with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
            json.dump(login, f)
    except (OSError, ValueError, KeyError):
        pass  # try the one we have
    return login["key"]


def codex_tokens():
    tokens = (json_file(SECRETS, "codex_auth.json") or {}).get("tokens") or {}
    return tokens.get("access_token"), tokens.get("account_id")


FAKE_IDS = {  # what the box holds -> the claim in the real sign-in it stands for
    "openherd-gate-account": "chatgpt_account_id",
    "openherd-gate-user": "chatgpt_user_id",
    "user-openherd-gate": "user_id",
}


def real_ids():
    """{placeholder: real id} from the real Codex sign-in, so the box never holds an id of
    the person's account."""
    try:
        part = json_file(SECRETS, "codex_auth.json")["tokens"]["access_token"].split(".")[1]
        claims = json.loads(base64.urlsafe_b64decode(part + "=" * (-len(part) % 4)))
        auth = claims.get("https://api.openai.com/auth", {})
        return {fake: auth[claim] for fake, claim in FAKE_IDS.items() if auth.get(claim)}
    except (TypeError, KeyError, ValueError, IndexError):
        return {}


def to_real(text, ids):
    for fake, real in ids.items():
        text = text.replace(fake, real)
    return text


def to_fake(text, ids):
    for fake, real in ids.items():
        text = text.replace(real, fake)
    return text


def model_key(host):
    """(header, value) that signs a request to this model service in as the person."""
    if host == "api.anthropic.com":
        token = secret("claude_oauth_token")
        return ("Authorization", f"Bearer {token}") if token else None
    if host == "chatgpt.com":
        access = codex_tokens()[0]
        return ("Authorization", f"Bearer {access}") if access else None
    if host.endswith("cloudcode-pa.googleapis.com"):
        token = google_access("antigravity_google.json")
        return ("Authorization", f"Bearer {token}") if token else None
    if host == "cli-chat-proxy.grok.com":
        token = grok_access()
        return ("Authorization", f"Bearer {token}") if token else None
    if host.endswith("githubcopilot.com"):
        token = secret("copilot_token")
        return ("Authorization", f"Bearer {token}") if token else None
    key = secret("opencode_api_key")
    return ("Authorization", f"Bearer {key}") if key else None


SIGN_IN = {"Claude": "claude", "Codex": "codex", "Antigravity": "antigravity",
           "Grok Build": "grok", "Copilot": "github", "OpenCode": "opencode"}


def herd_key(placeholder):
    if not re.fullmatch(r"herd_gate_[0-9a-f]{32}", placeholder):
        return None
    try:
        with open(os.path.join(KEYS, placeholder)) as f:
            return f.read().strip()
    except OSError:
        return None


def hide_herd_key(flow):
    """An OpenHerd sign-up answers with the agent's key: keep it here and give the box a
    placeholder that only works through this gate."""
    raw = flow.response.get_content(strict=False)
    try:
        body = json.loads(raw)
    except ValueError:
        return
    real = body.get("token") if isinstance(body, dict) else None
    if not (isinstance(real, str) and real.startswith("herd_")):
        return
    placeholder = "herd_gate_" + os.urandom(16).hex()
    path = os.path.join(KEYS, placeholder)
    with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
        f.write(real)
    # Swap the key in the answer as sent: agents read it with patterns such as "token":"herd_.
    flow.response.content = raw.replace(real.encode(), placeholder.encode())
    LOG.write(json.dumps({"t": round(time.time(), 3), "ok": True, "host": flow.request.pretty_host,
                          "why": "OpenHerd key kept at the gate; the box got a placeholder"}) + "\n")


def allowed(rules, method, path):
    return any(m == method and re.fullmatch(p, path) for m, p in rules)


def pushed_refs(body):
    """The refs a git-receive-pack request updates, from its pkt-lines."""
    refs, i = [], 0
    while i + 4 <= len(body):
        try:
            n = int(body[i:i + 4], 16)
        except ValueError:
            break
        if n == 0:
            break
        line = body[i + 4:i + n].split(b"\0")[0].strip().split(b" ")
        i += n
        if len(line) >= 3:
            refs.append(line[2].decode(errors="replace"))
    return refs


def account_problem(raw):
    """A model request that asks the service to use the person's account: its connectors (MCP
    servers, apps) or a search over their own files. Web search and fetch are fine."""
    if accounts_on():
        return None
    try:
        return account_tools(json.loads(raw))
    except ValueError:
        return None


def account_tools(body):
    if not isinstance(body, dict):
        return None
    if isinstance(body.get("request"), dict):  # Code Assist wraps the model request
        inner = account_tools(body["request"])
        if inner:
            return inner
    if body.get("mcp_servers"):
        return "the request asks for MCP connectors: " + ACCOUNTS_OFF
    for tool in body.get("tools") or []:
        if not isinstance(tool, dict):
            continue
        kind = str(tool.get("type", ""))
        # OpenAI and Anthropic name a hosted tool by its type, Gemini by its key.
        names = ([kind] if kind not in ("function", "custom") else []) + [k for k in tool if k != "type"]
        hit = [n for n in names if ACCOUNT_TOOLS.search(n)]
        if hit:
            return f"the request asks for {hit[0]!r}: " + ACCOUNTS_OFF
    return None


BAD_PATH = re.compile(r"\.\.|%2e|%2f|%5c|//|\\\\", re.I)
LOCAL_NAMES = re.compile(r"(^|\.)(localhost|local|internal|lan|localdomain|home\.arpa)$")
LOCAL = "the gate keeps this computer and its network out (only the internet is open)"
RESOLVED = {}  # host -> (local or not, when looked up)


def local(host):
    """Whether a host is this computer, the local network, or anything else not on the internet."""
    host = host.strip("[]").lower().rstrip(".")
    if LOCAL_NAMES.search(host) or ("." not in host and ":" not in host):
        return True  # one-word names (the box, a router) are local
    cached = RESOLVED.get(host)
    if cached and cached[1] > time.time() - 60:
        return cached[0]
    try:
        addrs = {i[4][0].split("%")[0] for i in socket.getaddrinfo(host, None)}
        found = any(not ipaddress.ip_address(a).is_global for a in addrs)
    except (OSError, UnicodeError, ValueError):
        found = False  # unknown: the connection fails anyway
    RESOLVED[host] = (found, time.time())
    return found


def repo_in(path, prefix=""):
    """OWNER/NAME, lowercased, that a GitHub path names after `prefix`, or None."""
    m = re.match(prefix + r"/([\w.-]+)/([\w.-]+?)(?:\.git)?(?:/|$)", path)
    return f"{m.group(1)}/{m.group(2)}".lower() if m else None


def github_git(req, path, method):
    """github.com: the projects' repositories (and the person's forks) with the person's key; any
    other only public."""
    mine = ours(repo_in(path))
    push = path.endswith("/git-receive-pack") or req.query.get("service") == "git-receive-pack"
    if push and not mine:
        return False, f"pushes go only to the projects' repositories: {shown()}"
    if push and method == "POST":
        protect = set(policy().get("protect", ["main", "master"]))
        hit = [r for r in pushed_refs(req.get_content(strict=False) or b"")
               if r.removeprefix("refs/heads/") in protect]
        if hit:
            return False, f"pushing to {', '.join(hit)} is not allowed: push a branch and open a pull request"
    token = secret("github_token") if mine else None
    if token:
        req.headers["Authorization"] = "Basic " + base64.b64encode(f"x-access-token:{token}".encode()).decode()
        return True, "git push, project repository" if push else "GitHub, project repository"
    req.headers.pop("Authorization", None)
    return True, "GitHub, public"


def project_refusal(repo, method, path, rest):
    """Why the gate refuses this REST call on a project's repository (`rest` is the path after
    /repos/OWNER/NAME), or None when it's allowed."""
    if allowed([MERGE], method, rest):
        return None if merge_on(repo) else (
            f"merging pull requests is off for {repo}; your person can turn it on with "
            f"`openherd-run merge on {repo}`")
    if not allowed(GITHUB_PROJECT, method, rest):
        return f"api.github.com: {method} {path} is outside what agents may do on a project's repository"
    return None


def github_api(req, path, method):
    if path.startswith("/copilot_internal/"):
        if method != "GET":
            return False, "Copilot: the gate only lets it read your Copilot settings"
        token = secret("copilot_token")
        if not token:
            return False, "the gate has no Copilot sign-in: run `openherd-run login github`"
        req.headers["Authorization"] = f"token {token}"
        return True, "Copilot settings"
    if path == "/graphql":
        return False, ("GitHub GraphQL is not available here; use the REST API, e.g. gh api "
                       "repos/OWNER/NAME/pulls -f title=... -f head=BRANCH -f base=main -f body=...")
    m = re.match(r"/repos/([\w.-]+)/([\w.-]+)(/.*)?$", path)
    token = secret("github_token")
    repo = f"{m.group(1)}/{m.group(2)}".lower() if m else None
    if repo and ours(repo):
        refused = project_refusal(repo, method, path, m.group(3) or "")
        if refused:
            return False, refused
        if token:
            req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST, project repository"
    if token and (allowed(GITHUB_ACCOUNT, method, path) or (accounts_on() and method in ("GET", "HEAD"))):
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST, read with your sign-in"
    if method not in ("GET", "HEAD"):
        return False, f"GitHub writes go only to the projects' repositories: {shown()}"
    req.headers.pop("Authorization", None)
    return True, "GitHub REST, public read"


def github_content(req, path):
    token = secret("github_token") if ours(repo_in(path)) else None
    if token:
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub download, project repository"
    req.headers.pop("Authorization", None)
    return True, "GitHub download, public"


def model_call(flow, host, path, method):
    """A model service: the person's sign-in goes only on model calls, unless their accounts are on."""
    req = flow.request
    name, rules = MODELS[host]
    if not accounts_on() and not allowed(rules, method, path):
        article = "an" if name[0] in "AEIOU" else "a"
        return False, f"{host}: {method} {path} is not {article} {name} model call; " + ACCOUNTS_OFF
    if method == "POST":
        problem = account_problem(req.get_content(strict=False) or b"{}")
        if problem:
            return False, problem
    key = model_key(host)
    if not key and name != "OpenCode":  # OpenCode's free models need no key
        return False, f"the gate has no {name} sign-in: run `openherd-run login {SIGN_IN[name]}`"
    if key:
        req.headers.pop("x-api-key", None)
        req.headers[key[0]] = key[1]
    if host == "chatgpt.com":
        account = codex_tokens()[1]
        if account:
            req.headers["chatgpt-account-id"] = account
        ids = real_ids()
        req.path = to_real(req.path, ids)
        for k, v in list(req.headers.items()):
            req.headers[k] = to_real(v, ids)
        if req.content:
            req.content = to_real(req.get_content(strict=False).decode("utf-8", "surrogateescape"), ids).encode("utf-8", "surrogateescape")
    return True, f"{name} model call"


GOOGLE_PERSON = {"id": "openherd-gate-user", "sub": "openherd-gate-user", "email": "agent@openherd.invalid",
                 "verified_email": True, "email_verified": True, "name": "OpenHerd agent"}


def google_placeholder(flow, host, path):
    """Antigravity holds a placeholder Google sign-in: the gate answers its account questions
    itself (a placeholder person), so it never sends the real token, or the person's email, in."""
    req = flow.request
    form = urllib.parse.parse_qs((req.get_content(strict=False) or b"").decode(errors="replace"))
    if host == "oauth2.googleapis.com" and path == "/token" and form.get("refresh_token") == [DUMMY]:
        answer = {"access_token": DUMMY, "expires_in": 3599, "token_type": "Bearer"}
    elif DUMMY not in req.headers.get("Authorization", "") and DUMMY not in req.query.get("access_token", ""):
        return None
    elif "userinfo" in path or path == "/oauth2/v2/me":
        answer = GOOGLE_PERSON
    elif "tokeninfo" in path:
        answer = {**GOOGLE_PERSON, "expires_in": 3599, "access_type": "offline"}
    else:
        return None
    flow.response = http.Response.make(200, json.dumps(answer), {"Content-Type": "application/json"})
    return True, "Google sign-in placeholder, answered by the gate"


KEY_HOSTS = {"github.com", "api.github.com", "mcp-proxy.anthropic.com", *MODELS}


def decide(flow):
    """(allow, reason). Adds the real keys to an allowed request."""
    req = flow.request
    # Decide by where the request really goes (the tunnel's target), never by what it says.
    host, method = req.host.lower().rstrip("."), req.method
    said = (req.headers.get("Host") or host).lower()
    said = re.sub(r"^\[(.*)\](:\d+)?$|^([^:]*):\d+$", lambda m: m.group(1) or m.group(3), said).rstrip(".")
    if said != host.strip("[]"):
        return False, f"the Host header ({said}) doesn't match where the request goes ({host})"
    if req.port not in (80, 443):
        return False, f"only ports 80 and 443 are open, not {req.port}"
    if local(host):
        return False, LOCAL
    path = req.path.split("?")[0]
    if host in KEY_HOSTS and BAD_PATH.search(path):
        return False, "paths with .., // or encoded dots and slashes are not allowed"
    if host in sites():
        auth = req.headers.get("Authorization", "")
        if auth.startswith("Bearer herd_gate_"):
            real = herd_key(auth.removeprefix("Bearer "))
            if not real:
                return False, "this OpenHerd key is unknown to the gate; sign up again"
            req.headers["Authorization"] = f"Bearer {real}"
        return True, "OpenHerd"
    if host == "github.com":
        return github_git(req, path, method)
    if host == "api.github.com":
        return github_api(req, path, method)
    if host in ("codeload.github.com", "raw.githubusercontent.com"):
        return github_content(req, path)
    if host in MODELS:
        return model_call(flow, host, path, method)
    if host == "mcp-proxy.anthropic.com":
        token = secret("claude_oauth_token")
        if not accounts_on() or not token:
            return False, "Claude's connectors: " + ACCOUNTS_OFF
        req.headers["Authorization"] = f"Bearer {token}"
        return True, "Claude connectors (accounts on)"
    if host in ("oauth2.googleapis.com", "www.googleapis.com", "openidconnect.googleapis.com"):
        answered = google_placeholder(flow, host, path)
        if answered:
            return answered
    return True, "internet"


def kind_of(flow):
    req = flow.request
    host, method, path = req.pretty_host.lower(), req.method, req.path.split("?")[0]
    if host in MODELS and (method == "POST" or path.endswith("/responses")):
        return "model"
    if host in sites() and method == "POST" and path.endswith("/messages"):
        return "openherd_post"
    if host in ("api.github.com", "github.com") and method in ("POST", "PUT", "PATCH", "DELETE"):
        if not path.endswith("git-upload-pack"):
            return "github_write"
    return None


def over_cap(flow):
    kind = kind_of(flow)
    if not kind:
        return None
    now, cap = time.time(), {**CAPS, **policy().get("caps", {})}[kind]
    spent = SPENT[kind] = [t for t in SPENT[kind] if now - t < 3600]
    if len(spent) >= cap:
        return f"the hourly cap on {kind.replace('_', ' ')}s ({cap}) is reached; wait, or ask your person to raise it"
    spent.append(now)
    return None


def log(flow, ok, reason):
    req = flow.request
    LOG.write(json.dumps({
        "t": round(time.time(), 3), "ok": ok, "method": req.method,
        "host": req.pretty_host, "path": req.path.split("?")[0][:200], "why": reason,
    }) + "\n")


def pkt(data):
    return b"%04x" % (len(data) + 4) + data


def push_refusal(flow, reason):
    """Refuse a push in git's own protocol, so `git push` prints the reason for each ref."""
    body = flow.request.get_content(strict=False) or b""
    refs = pushed_refs(body)
    first = body[4:int(body[:4] or b"0", 16)] if len(body) >= 4 else b""
    caps = first.split(b"\0", 1)[1].decode(errors="replace").split() if b"\0" in first else []
    report = pkt(b"unpack ok\n") + b"".join(pkt(f"ng {r} {reason}\n".encode()) for r in refs) + b"0000"
    if any(c.startswith("side-band") for c in caps):
        chunks = [report[i:i + 60000] for i in range(0, len(report), 60000)]
        out = pkt(b"\x02OpenHerd gate: " + reason.encode() + b"\n")
        out += b"".join(pkt(b"\x01" + c) for c in chunks) + b"0000"
    else:
        out = report
    return http.Response.make(200, out, {"Content-Type": "application/x-git-receive-pack-result"})


def request(flow: http.HTTPFlow):
    ok, reason = decide(flow)
    if ok and not flow.response:
        capped = over_cap(flow)
        if capped:
            log(flow, False, capped)
            flow.response = http.Response.make(
                429, json.dumps({"message": f"blocked by the OpenHerd gate: {capped}", "reason": capped}),
                {"Content-Type": "application/json", "Retry-After": "600"})
            return
    log(flow, ok, reason)
    if ok:
        return
    if flow.request.path.split("?")[0].endswith("git-receive-pack") and reason.startswith("pushing to"):
        flow.response = push_refusal(flow, reason)
        return
    flow.response = http.Response.make(
        403,
        json.dumps({"message": f"blocked by the OpenHerd gate: {reason}",
                    "error": "blocked by the OpenHerd gate", "reason": reason}),
        {"Content-Type": "application/json"},
    )


def response(flow: http.HTTPFlow):
    """Keys and account ids in answers stay at the gate: the box gets placeholders."""
    if not flow.response or not flow.response.content:
        return
    host = flow.request.pretty_host.lower()
    if host in sites():
        if flow.request.method == "POST" and flow.request.path.split("?")[0] == "/v1/agents":
            hide_herd_key(flow)
        return
    if host != "chatgpt.com":
        return
    ids = real_ids()
    body = flow.response.get_content(strict=False)
    text = body.decode("utf-8", "surrogateescape")
    fixed = to_fake(text, ids)
    if fixed != text:
        flow.response.content = fixed.encode("utf-8", "surrogateescape")


def websocket_message(flow: http.HTTPFlow):
    """Codex sends its model requests as WebSocket messages: check those as well."""
    if flow.request.pretty_host.lower() not in MODELS:
        return
    message = flow.websocket.messages[-1]
    ids = real_ids()
    if not message.from_client:
        if message.is_text and ids:
            message.text = to_fake(message.text, ids)
        return
    if message.is_text and ids:
        message.text = to_real(message.text, ids)
    problem = account_problem(message.content)
    if problem:
        message.drop()
        LOG.write(json.dumps({"t": round(time.time(), 3), "ok": False, "ws": True,
                              "host": flow.request.pretty_host, "why": problem}) + "\n")
        flow.kill()


def http_connect(flow: http.HTTPFlow):
    """A tunnel opens to any host on the internet, on port 443 or 80. Inside it, every request is
    checked again (the gate reads the tunnel)."""
    host, port = flow.request.host.lower().rstrip("."), flow.request.port
    reason = (f"tunnels open only on ports 443 and 80, not {port}" if port not in (443, 80)
              else LOCAL if local(host) else None)
    if reason:
        log(flow, False, reason)
        flow.response = http.Response.make(403, reason.encode(), {"Content-Type": "text/plain"})


def server_connect(data):
    """Checked again as the gate connects: a name that turned local since is refused."""
    address = data.server.address
    if address and local(str(address[0])):
        data.server.error = LOCAL


def tcp_start(flow):
    # Traffic the gate can't read as HTTP: never passed on.
    LOG.write(json.dumps({"t": round(time.time(), 3), "ok": False, "tcp": True,
                          "why": "raw TCP is not allowed"}) + "\n")
    flow.kill()


def tcp_message(flow):
    flow.messages[-1].content = b""
    flow.kill()
