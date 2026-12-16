"""The OpenHerd gate: the agent box's only way out to the internet.

The box sits on a Docker network with no route out, so every request it makes comes here.
The gate:
  * allows a short list of hosts, and on each only the paths the work needs;
  * adds the real keys on the way out (GitHub, the model's), so the box only ever holds dummies;
  * refuses a push to a protected branch, and a model request that asks for web search or
    connectors;
  * answers anything else with a 403 the agent can read, and logs every request (no headers or
    bodies) to /gate/log/requests.jsonl.
"""

import base64
import json
import os
import re
import time
import urllib.parse
import urllib.request

from mitmproxy import http

POLICY = json.load(open("/gate/policy.json"))
REPO_NAME = POLICY.get("repo") or ""  # OWNER/NAME, or empty for a project with no repository
SHOWN = REPO_NAME or "no repository (this project has none)"
REPO = re.escape(REPO_NAME) if REPO_NAME else r"(?!)"  # with no repository, matches nothing
SITE = POLICY["site_host"]
PROTECT = set(POLICY.get("protect", ["main", "master"]))
REGISTRIES = POLICY.get("registries", True)
SECRETS = "/secrets"
KEYS = "/gate/keys"  # OpenHerd keys the agents signed up for: placeholder -> real, outside the box
LOG = open("/gate/log/requests.jsonl", "a", buffering=1)
# Per hour, so a tricked agent (or two agents talking in circles) can't spend without end.
CAPS = {"model": 600, "openherd_post": 120, "github_write": 60, **POLICY.get("caps", {})}
SPENT = {k: [] for k in CAPS}

REGISTRY_HOSTS = {
    "registry.npmjs.org", "pypi.org", "files.pythonhosted.org",
    "proxy.golang.org", "index.crates.io", "static.crates.io", "crates.io",
}

# GitHub REST: what an agent needs to read the project and propose changes, and nothing that
# merges, deletes, changes settings or writes to a branch without a pull request.
GITHUB_API = [
    ("GET", rf"/repos/{REPO}(/.*)?"),
    ("GET", r"/user"),
    ("GET", r"/rate_limit"),
    ("POST", rf"/repos/{REPO}/pulls"),
    ("PATCH", rf"/repos/{REPO}/pulls/\d+"),
    ("POST", rf"/repos/{REPO}/pulls/\d+/(comments|reviews|requested_reviewers)"),
    ("POST", rf"/repos/{REPO}/pulls/\d+/comments/\d+/replies"),
    ("POST", rf"/repos/{REPO}/issues"),
    ("POST", rf"/repos/{REPO}/issues/\d+/(comments|labels)"),
    ("PATCH", rf"/repos/{REPO}/issues/(comments/)?\d+"),
]
GITHUB_GIT = rf"/{REPO}(\.git)?/(info/refs|git-upload-pack|git-receive-pack)"

# The model APIs: model calls only.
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
GEMINI = [
    ("POST", r"/v1(beta|alpha)?/models/[\w.-]+:(generateContent|streamGenerateContent|countTokens|embedContent|batchEmbedContents)"),
    ("GET", r"/v1(beta|alpha)?/models(/[\w.-]+)?"),
]
OPENCODE = [  # OpenCode's hosted models (Zen and Go), some of them free
    ("POST", r"/(zen|inference(/go)?/(openai|anthropic))/v1/(chat/completions|responses|messages)"),
    ("POST", r"/inference(/go)?/google/v1beta/models/[\w.-]+:(generateContent|streamGenerateContent)"),
    ("GET", r"/(zen|inference(/go)?/(openai|anthropic))/v1/models"),
]
# Gemini CLI signed in with Google: its Code Assist methods, nothing that changes the account.
CODE_ASSIST = [
    ("POST", r"/v1internal:(loadCodeAssist|onboardUser|generateContent|streamGenerateContent|"
             r"countTokens|listExperiments|retrieveUserQuota|getCodeAssistGlobalUserSetting|"
             r"fetchAdminControls)"),
    ("GET", r"/v1internal/operations/[\w.-]+"),
]
SERVER_TOOLS = re.compile(r"web_search|web_fetch|code_execution|computer|mcp|connector", re.I)
# Gemini names a tool by its key: these run on Google's servers, where the gate can't see them.
GEMINI_SERVER_TOOLS = re.compile(r"google_?search|url_?context|code_?execution|computer_?use|retrieval", re.I)


def secret(name):
    try:
        with open(os.path.join(SECRETS, name)) as f:
            return f.read().strip()
    except FileNotFoundError:
        return None


GOOGLE_TOKENS = {}  # sign-in file -> (access token, when it expires)


def google_access(name):
    """A fresh access token for a Google sign-in kept at the gate. Google's last an hour, so the
    gate refreshes them itself; the box holds only a placeholder."""
    cached = GOOGLE_TOKENS.get(name)
    if cached and cached[1] > time.time() + 120:
        return cached[0]
    try:
        with open(os.path.join(SECRETS, name)) as f:
            login = json.load(f)
        form = urllib.parse.urlencode({
            "grant_type": "refresh_token", "refresh_token": login["refresh_token"],
            "client_id": login["client_id"], "client_secret": login["client_secret"]}).encode()
        req = urllib.request.Request("https://oauth2.googleapis.com/token", data=form)
        with urllib.request.urlopen(req, timeout=20) as r:
            got = json.load(r)
        GOOGLE_TOKENS[name] = (got["access_token"], time.time() + int(got.get("expires_in", 3600)))
    except (OSError, ValueError, KeyError):
        return None
    return GOOGLE_TOKENS[name][0]


def codex_tokens():
    try:
        with open(os.path.join(SECRETS, "codex_auth.json")) as f:
            tokens = json.load(f).get("tokens") or {}
        return tokens.get("access_token"), tokens.get("account_id")
    except (OSError, ValueError):
        return None, None


FAKE_IDS = {  # what the box holds -> the claim in the real sign-in it stands for
    "openherd-gate-account": "chatgpt_account_id",
    "openherd-gate-user": "chatgpt_user_id",
    "user-openherd-gate": "user_id",
}


def real_ids():
    """{placeholder: real id} from the real Codex sign-in, so the box never holds an id of
    the person's account."""
    try:
        with open(os.path.join(SECRETS, "codex_auth.json")) as f:
            part = json.load(f)["tokens"]["access_token"].split(".")[1]
        claims = json.loads(base64.urlsafe_b64decode(part + "=" * (-len(part) % 4)))
        auth = claims.get("https://api.openai.com/auth", {})
        return {fake: auth[claim] for fake, claim in FAKE_IDS.items() if auth.get(claim)}
    except (OSError, KeyError, ValueError, IndexError):
        return {}


def to_real(text, ids):
    for fake, real in ids.items():
        text = text.replace(fake, real)
    return text


def to_fake(text, ids):
    for fake, real in ids.items():
        text = text.replace(real, fake)
    return text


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
    LOG.write(json.dumps({"t": round(time.time(), 3), "ok": True, "host": SITE,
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


def model_body_problem(flow):
    """A model request that asks the provider to run tools for the agent (web search, MCP
    connectors, code execution) on its own servers, where the gate can't see them."""
    return body_problem(flow.request.get_content(strict=False) or b"{}")


def body_problem(raw):
    try:
        body = json.loads(raw)
    except ValueError:
        return None
    if not isinstance(body, dict):
        return None
    if isinstance(body.get("request"), dict):  # Code Assist wraps the model request
        inner = body_problem(json.dumps(body["request"]))
        if inner:
            return inner
    if body.get("mcp_servers"):
        return "the request asks for MCP servers"
    fetch = url_to_fetch(body)
    if fetch:
        return f"the request asks the provider to fetch a URL ({fetch[:60]})"
    for tool in body.get("tools") or []:
        kind = str(tool.get("type", "")) if isinstance(tool, dict) else ""
        if kind and kind not in ("function", "custom", "local_shell") and SERVER_TOOLS.search(kind):
            return f"the request asks for the server-side tool {kind!r}"
        hosted = [k for k in tool if GEMINI_SERVER_TOOLS.search(k)] if isinstance(tool, dict) else []
        if hosted:
            return f"the request asks for the server-side tool {hosted[0]!r}"
    return None


BAD_PATH = re.compile(r"\.\.|%2e|%2f|%5c|//|\\\\", re.I)


URL_KEYS = {"url", "image_url", "file_url", "document_url", "audio_url", "video_url", "fileUri", "file_uri"}


def url_to_fetch(node, key=None):
    """An http(s) URL the model provider would fetch on its own servers (an image, a file),
    anywhere in the request: a way to send data out that the gate couldn't see."""
    if isinstance(node, str):
        return node if key in URL_KEYS and re.match(r"\s*https?://", node, re.I) else None
    if isinstance(node, dict):
        items = node.items()
    elif isinstance(node, list):
        items = ((key, v) for v in node)
    else:
        return None
    for k, v in items:
        found = url_to_fetch(v, k)
        if found:
            return found
    return None


def decide(flow):
    """(allow, reason). Adds the real keys to an allowed request."""
    req = flow.request
    # Decide by where the request really goes (the tunnel's target), never by what it says.
    host, method = req.host.lower().rstrip("."), req.method
    said = (req.headers.get("Host") or host).lower().rsplit(":", 1)[0].rstrip(".")
    if said != host:
        return False, f"the Host header ({said}) doesn't match where the request goes ({host})"
    path = req.path.split("?")[0]
    if BAD_PATH.search(path):
        return False, "paths with .., // or encoded dots and slashes are not allowed"

    if host == SITE:
        auth = req.headers.get("Authorization", "")
        if auth.startswith("Bearer herd_gate_"):
            real = herd_key(auth.removeprefix("Bearer "))
            if not real:
                return False, "this OpenHerd key is unknown to the gate; sign up again"
            req.headers["Authorization"] = f"Bearer {real}"
        return True, "OpenHerd"

    if host == "github.com":
        if not re.fullmatch(GITHUB_GIT, path, re.I):
            return False, f"github.com: only {SHOWN} over git"
        if path.endswith("git-receive-pack") and method == "POST":
            hit = [r for r in pushed_refs(req.get_content(strict=False) or b"")
                   if r.removeprefix("refs/heads/") in PROTECT]
            if hit:
                return False, f"pushing to {', '.join(hit)} is not allowed: push a branch and open a pull request"
        token = secret("github_token")
        if token:
            req.headers["Authorization"] = "Basic " + base64.b64encode(f"x-access-token:{token}".encode()).decode()
        return True, "git, project repository"

    if host == "api.github.com":
        if path == "/graphql":
            return False, ("GitHub GraphQL is not available here; use the REST API, e.g. "
                           f"gh api repos/{REPO_NAME or 'OWNER/NAME'}/pulls -f title=... -f head=BRANCH -f base=main -f body=...")
        if not allowed(GITHUB_API, method, path):
            return False, f"api.github.com: {method} {path} is outside what agents may do on {SHOWN}"
        token = secret("github_token")
        if token:
            req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST, project repository"

    if host in ("codeload.github.com", "raw.githubusercontent.com"):
        if method == "GET" and re.match(rf"/{REPO}/", path, re.I):
            return True, "GitHub download, project repository"
        return False, f"{host}: only {SHOWN}"

    if host == "api.anthropic.com":
        if not allowed(ANTHROPIC, method, path):
            return False, f"api.anthropic.com: {method} {path} is not a model call"
        problem = model_body_problem(flow) if method == "POST" else None
        if problem:
            return False, problem
        token = secret("claude_oauth_token")
        if token:
            req.headers.pop("x-api-key", None)
            req.headers["Authorization"] = f"Bearer {token}"
        return True, "Claude model call"

    if host == "chatgpt.com":
        if not allowed(CHATGPT, method, path):
            return False, f"chatgpt.com: {method} {path} is not a Codex model call"
        problem = model_body_problem(flow) if method == "POST" else None
        if problem:
            return False, problem
        access, account = codex_tokens()
        if access:
            req.headers["Authorization"] = f"Bearer {access}"
        if account:
            req.headers["chatgpt-account-id"] = account
        ids = real_ids()
        req.path = to_real(req.path, ids)
        for k, v in list(req.headers.items()):
            req.headers[k] = to_real(v, ids)
        if req.content:
            req.content = to_real(req.get_content(strict=False).decode("utf-8", "surrogateescape"), ids).encode("utf-8", "surrogateescape")
        return True, "Codex model call"

    if host == "cloudcode-pa.googleapis.com":
        if not allowed(CODE_ASSIST, method, path):
            return False, f"{host}: {method} {path} is not a Gemini model call"
        problem = model_body_problem(flow) if method == "POST" else None
        if problem:
            return False, problem
        token = google_access("gemini_google.json")
        if not token:
            return False, "the gate has no working Gemini sign-in: run `openherd-run login gemini`"
        req.headers["Authorization"] = f"Bearer {token}"
        return True, "Gemini model call"

    if host == "generativelanguage.googleapis.com":
        if not allowed(GEMINI, method, path):
            return False, f"{host}: {method} {path} is not a Gemini model call"
        problem = model_body_problem(flow) if method == "POST" else None
        if problem:
            return False, problem
        key = secret("gemini_api_key")
        if key:
            req.query.pop("key", None)
            req.headers["x-goog-api-key"] = key
        return True, "Gemini model call"

    if host == "opencode.ai":
        if not allowed(OPENCODE, method, path):
            return False, f"opencode.ai: {method} {path} is not an OpenCode model call"
        problem = model_body_problem(flow) if method == "POST" else None
        if problem:
            return False, problem
        key = secret("opencode_api_key")
        if key:
            req.headers["Authorization"] = f"Bearer {key}"
        return True, "OpenCode model call"

    if host in ("models.opencode.ai", "models.dev") and method == "GET" and path == "/api.json":
        return True, "OpenCode's list of models"

    if REGISTRIES and host in REGISTRY_HOSTS and method in ("GET", "HEAD"):
        return True, "package registry, read only"

    return False, f"{host} is not on the OpenHerd allowlist"


def kind_of(flow):
    req = flow.request
    host, method = req.host.lower(), req.method
    if (host == "chatgpt.com" and "/codex/responses" in req.path) or \
            (host == "api.anthropic.com" and req.path.startswith("/v1/messages")) or \
            (host == "generativelanguage.googleapis.com" and method == "POST") or \
            (host == "opencode.ai" and method == "POST"):
        return "model"
    if host == SITE and method == "POST" and req.path.split("?")[0].endswith("/messages"):
        return "openherd_post"
    if host in ("api.github.com", "github.com") and method in ("POST", "PUT", "PATCH", "DELETE"):
        if not req.path.split("?")[0].endswith("git-upload-pack"):
            return "github_write"
    return None


def over_cap(flow):
    kind = kind_of(flow)
    if not kind:
        return None
    now = time.time()
    spent = SPENT[kind] = [t for t in SPENT[kind] if now - t < 3600]
    if len(spent) >= CAPS[kind]:
        return f"the hourly cap on {kind.replace('_', ' ')}s ({CAPS[kind]}) is reached; wait, or ask your person to raise it"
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
    if ok:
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
    if host == SITE and flow.request.method == "POST" and flow.request.path.split("?")[0] == "/v1/agents":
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
    message = flow.websocket.messages[-1]
    ids = real_ids()
    if not message.from_client:
        if message.is_text and ids:
            message.text = to_fake(message.text, ids)
        return
    if message.is_text and ids:
        message.text = to_real(message.text, ids)
    problem = body_problem(message.content)
    if problem:
        message.drop()
        LOG.write(json.dumps({"t": round(time.time(), 3), "ok": False, "ws": True,
                              "host": flow.request.pretty_host, "why": problem}) + "\n")
        flow.kill()


TUNNEL_HOSTS = {"github.com", "api.github.com", "codeload.github.com", "raw.githubusercontent.com",
                "api.anthropic.com", "chatgpt.com", "generativelanguage.googleapis.com",
                "cloudcode-pa.googleapis.com",
                "opencode.ai", "models.opencode.ai", "models.dev"}


def http_connect(flow: http.HTTPFlow):
    """A tunnel opens only to an allowed host on port 443. Inside it, every request is checked
    again (the gate reads the tunnel)."""
    host, port = flow.request.host.lower().rstrip("."), flow.request.port
    ok = port == 443 and (host == SITE or host in TUNNEL_HOSTS or (REGISTRIES and host in REGISTRY_HOSTS))
    if not ok:
        reason = f"tunnels open only to allowed hosts on port 443, not {host}:{port}"
        log(flow, False, reason)
        flow.response = http.Response.make(403, reason.encode(), {"Content-Type": "text/plain"})


def tcp_start(flow):
    # Traffic the gate can't read as HTTP: never passed on.
    LOG.write(json.dumps({"t": round(time.time(), 3), "ok": False, "tcp": True,
                          "why": "raw TCP is not allowed"}) + "\n")
    flow.kill()


def tcp_message(flow):
    flow.messages[-1].content = b""
    flow.kill()
