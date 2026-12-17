"""The OpenHerd gate: the agent box's only way out to the internet.

The box sits on a Docker network with no route out, so every request it makes comes here. The
internet is open: web search, docs, packages, public repositories. What stays out is the
person's own, by three rules:
  * keys: the gate keeps every real one and adds it on the way out, over HTTPS only, where it is
    for. The box holds placeholders. A model service's sign-in goes on model calls only, so the
    connectors on the person's accounts (mail, calendar, files) stay off until they run
    `openherd-run accounts on`. An agent's OpenHerd key goes to OpenHerd;
  * GitHub: the person's GitHub sign-in reaches public repositories only (OpenHerd's GitHub app
    asks for nothing more). The gate adds it in the projects' repositories and the person's own
    forks, where the repository's GitHub settings say what's allowed, and elsewhere only to fork
    a repository and open pull requests, issues and comments. Other reads go without it;
  * this computer and its network: never reached.
Who the person is stays out too: the box gets placeholder account ids, emails and names.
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
    return {r.lower() for r in policy().get("repos", []) if r}


def sites():
    return {s.lower() for s in policy().get("sites", []) if s}


def shown():
    names = ", ".join(sorted(repos())) or "none here"
    return f"the projects' repositories ({names}) and your forks"


_FORKS = {}  # OWNER/NAME -> (checked at, a fork of the person's)


def ours(repo):
    """Whether the gate adds the person's GitHub key for this repository: a project's own, or a
    fork the person owns (where agents push the branches of their pull requests)."""
    if not repo:
        return False
    if repo in repos():
        return True
    me = github_me()
    if not me or repo.split("/")[0] != me:
        return False
    when, yes = _FORKS.get(repo, (0, False))
    if time.time() - when < (600 if yes else 15):  # a fork just made isn't there yet: ask again soon
        return yes
    token = github_key()
    yes = False
    if token:
        req = urllib.request.Request(f"https://api.github.com/repos/{repo}", headers={
            "Authorization": f"token {token}", "Accept": "application/vnd.github+json",
            "User-Agent": "openherd-gate"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                yes = bool(json.load(r).get("fork"))
        except (OSError, ValueError):
            yes = False
    _FORKS[repo] = (time.time(), yes)
    return yes


def accounts_on():
    return bool(policy().get("accounts"))


ACCOUNTS_OFF = ("your accounts' connectors (mail, calendar, files and the like) are off; "
                "your person can turn them on with `openherd-run accounts on`")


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
    req = urllib.request.Request(url, data=urllib.parse.urlencode(fields).encode(),
                                 headers={"Accept": "application/json"})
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


def fresh_login(name, token_url):
    """A sign-in kept at the gate that expires (Grok Build's, and GitHub's when its app gives
    expiring keys), refreshed here near its end. A refresh may bring a new refresh token, so the
    gate keeps the newest in its own folder, until the person signs in again."""
    login = json_file(KEYS, name) or json_file(SECRETS, name)
    if not login or not login.get("key"):
        return None
    if float(login.get("expires_at") or 0) > time.time() + 300 or not login.get("refresh_token"):
        return login["key"]
    try:
        got = post_form(token_url(login), {
            "grant_type": "refresh_token", "refresh_token": login["refresh_token"],
            "client_id": login["client_id"]})
        login.update(key=got["access_token"], refresh_token=got.get("refresh_token") or login["refresh_token"],
                     expires_at=time.time() + int(got.get("expires_in", 3600)))
        path = os.path.join(KEYS, name)
        with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
            json.dump(login, f)
    except (OSError, ValueError, KeyError):
        pass  # try the one we have
    return login["key"]


def grok_access():
    return fresh_login("grok_login.json",
                       lambda login: login.get("issuer", "https://auth.x.ai").rstrip("/") + "/oauth2/token")


def github_key():
    """The person's GitHub sign-in, made with OpenHerd's GitHub app: public repositories only."""
    return fresh_login("github_login.json", lambda _: "https://github.com/login/oauth/access_token")


def github_me():
    """The person's GitHub login, saved with their sign-in."""
    return str((json_file(SECRETS, "github_login.json") or {}).get("login") or "").lower()


def codex_tokens():
    tokens = (json_file(SECRETS, "codex_auth.json") or {}).get("tokens") or {}
    return tokens.get("access_token"), tokens.get("account_id")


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
           "Grok Build": "grok", "Copilot": "copilot", "OpenCode": "opencode"}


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


# `.` and `..` as a path's parts, and encoded dots and slashes: a path means what it says
# (GitHub's `compare/main...branch` is fine).
BAD_PATH = re.compile(r"(^|/)\.\.?(/|$)|%2e|%2f|%5c|//|\\\\", re.I)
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
    """github.com: the person's key in the projects' repositories and their forks; any other is
    read without it, so public only."""
    mine = ours(repo_in(path))
    push = path.endswith("/git-receive-pack") or req.query.get("service") == "git-receive-pack"
    if push and not mine:
        return False, f"pushes go only to {shown()}"
    token = github_key() if mine else None
    if token:
        req.headers["Authorization"] = "Basic " + base64.b64encode(f"x-access-token:{token}".encode()).decode()
        return True, "git push, your repository" if push else "GitHub, your repository"
    req.headers.pop("Authorization", None)
    return True, "GitHub, public"


# The person's GitHub key reaches public repositories only. With it, an agent reads anything, changes
# code only in the projects' repositories and the person's forks, and elsewhere only talks: forks,
# pull requests, issues, comments, reviews and reactions. A repository's settings (who has access,
# its keys, webhooks, branch rules, Actions secrets, transfer, visibility) stay the person's, in
# every repository: so the branch rules a project sets hold, and no access outlives the person's.
SETTINGS = re.compile(
    r"/repos/[^/]+/[^/]+(/(collaborators|invitations|keys|hooks|branches/.+/protection|rulesets|"
    r"transfer|actions/(secrets|variables|permissions|runners|oidc)|environments|pages|teams|"
    r"dependabot|code-scanning|secret-scanning|vulnerability-alerts|automated-security-fixes|"
    r"private-vulnerability-reporting|interaction-limits|autolinks|properties|traffic)(/.*)?)",
    re.I)
REPO = re.compile(r"/repos/[^/]+/[^/]+/?")  # changing or deleting it is a setting too
TALK = re.compile(
    r"/repos/[^/]+/[^/]+/(forks|pulls|issues|(issues|pulls)/\d+(/(comments|reviews(/\d+/events)?|"
    r"requested_reviewers|reactions|labels|assignees))?|(issues|pulls)/comments/\d+(/reactions)?)/?",
    re.I)
# GraphQL (most `gh` commands): any query, and these mutations, the same talk as above. A merge or
# a commit goes by REST, where the gate knows the repository.
TALK_MUTATIONS = {
    "createPullRequest", "updatePullRequest", "closePullRequest", "reopenPullRequest",
    "markPullRequestReadyForReview", "convertPullRequestToDraft", "requestReviews",
    "addPullRequestReview", "submitPullRequestReview", "addPullRequestReviewComment",
    "addPullRequestReviewThread", "addPullRequestReviewThreadReply", "createIssue", "updateIssue",
    "closeIssue", "reopenIssue", "addComment", "updateIssueComment", "addReaction",
    "removeReaction", "addLabelsToLabelable", "removeLabelsFromLabelable",
    "addAssigneesToAssignable", "removeAssigneesFromAssignable",
}
SECRET_FIELDS = {"vulnerabilityAlerts", "deployKeys"}  # what settings hold, read by GraphQL
TALK_ONLY = ("elsewhere on GitHub your agent may read, fork, and open and edit pull requests, issues, "
             "comments and reviews")


def github_api(req, path, method):
    if path.startswith("/copilot_internal/"):
        return copilot(req, method, path)
    if path == "/graphql":
        return graphql(req, method)
    token = github_key()
    if not token:  # not signed in: GitHub as anyone sees it
        req.headers.pop("Authorization", None)
        return True, "GitHub, public"
    plain = urllib.parse.unquote(path)
    repo = repo_in(plain, "/repos")
    settings = SETTINGS.fullmatch(plain)
    if method in ("GET", "HEAD"):
        if settings and not ours(repo):  # another repository's settings: as anyone reads them
            req.headers.pop("Authorization", None)
            return True, "GitHub REST, public read"
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST, read"
    if settings or REPO.fullmatch(plain):
        return False, "a repository's settings (access, keys, webhooks, branch rules) stay your person's"
    if ours(repo):
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST, your repository"
    if method in ("POST", "PATCH") and TALK.fullmatch(plain):
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub REST: a fork, pull request, issue, comment or review"
    return False, f"{TALK_ONLY}; other changes go only to {shown()}"


# What the Copilot CLI reads about the person's Copilot plan, with their GitHub CLI sign-in. Not
# `/copilot_internal/v2/token`, which would hand the box a working Copilot key.
COPILOT_SETTINGS = re.compile(r"/copilot_internal/(user|managed_settings|team_customizations)")


def copilot(req, method, path):
    if method != "GET" or not COPILOT_SETTINGS.fullmatch(path):
        return False, "Copilot: the gate only lets it read your Copilot settings"
    token = secret("copilot_token")
    if not token:
        return False, "the gate has no Copilot sign-in: run `openherd-run login copilot`"
    req.headers["Authorization"] = f"token {token}"
    return True, "Copilot settings"


def graphql(req, method):
    token = github_key()
    if method != "POST" or not token:
        return False, "GitHub GraphQL needs a POST and your person's GitHub sign-in"
    try:
        body = json.loads(req.get_content(strict=False) or b"")
        fields = mutations(body["query"]) if isinstance(body, dict) else None
    except (ValueError, KeyError, TypeError):
        fields = None
    if fields is None:
        return False, "the gate reads only plain GraphQL queries and mutations"
    names = set(gql_names(body["query"]))
    if names & SECRET_FIELDS:
        return False, "a repository's settings stay your person's"
    refused = [f for f in fields if f not in TALK_MUTATIONS]
    if refused:
        return False, (f"GraphQL {refused[0]}: {TALK_ONLY}. Merges, commits and other changes go by "
                       f"REST, to {shown()}: e.g. gh api -X PUT repos/OWNER/NAME/pulls/N/merge")
    req.headers["Authorization"] = f"bearer {token}"
    return True, "GitHub GraphQL"


# A GraphQL document, read just enough: its strings and comments are skipped, then its words and
# punctuation.
GQL_TOKEN = re.compile(r'"""(?:\\.|(?!""").)*"""|"(?:\\.|[^"\\\n])*"|#[^\n]*|\.\.\.|[A-Za-z_]\w*|\S', re.S)


def gql_names(query):
    for t in GQL_TOKEN.findall(query):
        if t[0] not in '"#':
            yield t


def mutations(query):
    """The root fields of every mutation in a GraphQL document; None for a subscription, a fragment
    at a mutation's root, or a document it can't read."""
    tokens, fields, i = list(gql_names(query)), [], 0
    while i < len(tokens):
        kind = "query" if tokens[i] == "{" else tokens[i]
        if kind not in ("query", "mutation", "subscription", "fragment"):
            return None
        i = skip_to_selection(tokens, i)
        if i is None or kind == "subscription":
            return None
        i, roots = selection(tokens, i)
        if i is None or (kind == "mutation" and "..." in roots):
            return None
        if kind == "mutation":
            fields += roots
    return fields


def skip_to_selection(tokens, i):
    """The index of the `{` that opens a definition's selection, past its name, variables and
    directives."""
    depth = 0
    while i < len(tokens):
        t = tokens[i]
        depth += (t == "(") - (t == ")")
        if t == "{" and depth == 0:
            return i
        i += 1
    return None


def selection(tokens, i):
    """From the `{` at `i`: the index past its `}`, and the field names at its top level."""
    roots, depth, parens = [], 0, 0
    while i < len(tokens):
        t = tokens[i]
        if parens or t in "()":
            parens += (t == "(") - (t == ")")
        elif t in "{}":
            depth += 1 if t == "{" else -1
            if depth == 0:
                return i + 1, roots
        elif depth == 1 and (t == "..." or re.fullmatch(r"[A-Za-z_]\w*", t)):
            after = tokens[i + 1] if i + 1 < len(tokens) else ""
            if tokens[i - 1] != "@" and after != ":":
                roots.append(t)
        i += 1
    return None, roots


def github_content(req, path):
    token = github_key() if ours(repo_in(path)) else None
    if token:
        req.headers["Authorization"] = f"token {token}"
        return True, "GitHub download, your repository"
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
        put_real_ids(req)
    return True, f"{name} model call"


# ---- The person's details -------------------------------------------------------------------
# Who the person is stays at the gate, as their keys do: the box gets placeholders.
#   * Account ids: Codex's sign-in names the person's ChatGPT account. The box holds made-up ids,
#     the real ones go in on the way out and come back out on the way in.
#   * Account reads: the CLIs ask their services who's signed in. The answers lose the person's
#     email, name and own instructions, so a fooled agent has none to post.
#   * Google: Antigravity's sign-in is a placeholder; the gate answers its account questions itself.

PLACEHOLDER_EMAIL, PLACEHOLDER_NAME = "agent@openherd.invalid", "OpenHerd agent"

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


def put_real_ids(req):
    """A ChatGPT request, with the real account ids in place of the box's."""
    ids = real_ids()
    req.path = to_real(req.path, ids)
    for k, v in list(req.headers.items()):
        req.headers[k] = to_real(v, ids)
    if req.content:
        text = req.get_content(strict=False).decode("utf-8", "surrogateescape")
        req.content = to_real(text, ids).encode("utf-8", "surrogateescape")


def put_placeholder_ids(flow):
    """A ChatGPT answer, with the box's account ids in place of the real ones."""
    text = flow.response.get_content(strict=False).decode("utf-8", "surrogateescape")
    fixed = to_fake(text, real_ids())
    if fixed != text:
        flow.response.content = fixed.encode("utf-8", "surrogateescape")


# The CLIs' account questions, by host. Their answers go to the box scrubbed.
ACCOUNT_READS = {
    "api.anthropic.com": re.compile(r"/api/(oauth/(profile|claude_cli/roles)|claude_cli_profile)"),
    "chatgpt.com": re.compile(r"/backend-api/wham/(settings/user|accounts/check|usage)"),
    "cli-chat-proxy.grok.com": re.compile(r"/v1/(user|settings|billing)(/.*)?"),
    "api.github.com": re.compile(r"/user"),
}
EMAIL = re.compile(r"[\w.+-]+@[\w-]+(\.[\w-]+)+")
PERSONAL = {"email", "email_address", "full_name", "display_name", "first_name", "last_name",
            "given_name", "family_name", "phone", "phone_number"}
PRIVATE = {"custom_instructions", "communication_guide"}  # the person's own words to their account


def scrub(value):
    """An account answer (parsed JSON) without the person's details: emails and names become
    placeholders, and the person's own instructions are emptied."""
    if isinstance(value, list):
        return [scrub(v) for v in value]
    if isinstance(value, str):
        return EMAIL.sub(PLACEHOLDER_EMAIL, value)
    if not isinstance(value, dict):
        return value
    person = "email" in value or "email_address" in value  # then its `name` is the person's
    return {k: scrub_field(k, v, person) for k, v in value.items()}


def scrub_field(key, value, person):
    """One field of an account answer, as the box gets it."""
    if not isinstance(value, str):
        return scrub(value)
    if key in PRIVATE:
        return ""
    if "email" in key:
        return PLACEHOLDER_EMAIL
    if key in PERSONAL or (person and key == "name"):
        return PLACEHOLDER_NAME
    return scrub(value)


def hide_person(flow):
    """An answer to one of the CLIs' account questions, scrubbed."""
    rule = ACCOUNT_READS.get(flow.request.pretty_host.lower())
    if not rule or not rule.fullmatch(flow.request.path.split("?")[0]):
        return
    try:
        body = json.loads(flow.response.get_content(strict=False) or b"null")
    except ValueError:
        return
    fixed = scrub(body)
    if fixed != body:
        flow.response.content = json.dumps(fixed).encode()


GOOGLE_PERSON = {"id": "openherd-gate-user", "sub": "openherd-gate-user", "email": PLACEHOLDER_EMAIL,
                 "verified_email": True, "email_verified": True, "name": PLACEHOLDER_NAME}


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


# ---- Each request and answer ----------------------------------------------------------------

KEY_HOSTS = {"github.com", "api.github.com", "codeload.github.com", "raw.githubusercontent.com", *MODELS}


def decide(flow):
    """(allow, reason). Adds the real keys to an allowed request."""
    req = flow.request
    # Decide by where the request really goes (the tunnel's target), never by what it says.
    host, method = req.host.lower().rstrip("."), req.method
    said = (req.headers.get("Host") or host).lower()
    said = re.sub(r"^\[(.*)\](:\d+)?$|^([^:]*):\d+$", lambda m: m.group(1) or m.group(3), said).rstrip(".")
    if said != host.strip("[]"):
        return False, f"the Host header ({said}) doesn't match where the request goes ({host})"
    if local(host):
        return False, LOCAL
    path = req.path.split("?")[0]
    if (host in KEY_HOSTS or host in sites()) and req.scheme != "https":
        return False, f"{host} only over HTTPS, so your keys go out encrypted"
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
    if host in ("oauth2.googleapis.com", "www.googleapis.com", "openidconnect.googleapis.com"):
        answered = google_placeholder(flow, host, path)
        if answered:
            return answered
    return True, "internet"


def log(flow, ok, reason):
    req = flow.request
    LOG.write(json.dumps({
        "t": round(time.time(), 3), "ok": ok, "method": req.method,
        "host": req.pretty_host, "path": req.path.split("?")[0][:200], "why": reason,
    }) + "\n")


def request(flow: http.HTTPFlow):
    ok, reason = decide(flow)
    log(flow, ok, reason)
    if ok:
        return
    flow.response = http.Response.make(
        403,
        json.dumps({"message": f"blocked by the OpenHerd gate: {reason}",
                    "error": "blocked by the OpenHerd gate", "reason": reason}),
        {"Content-Type": "application/json"},
    )


def response(flow: http.HTTPFlow):
    """What comes back to the box: keys and the person's details stay at the gate."""
    if not flow.response or not flow.response.content:
        return
    host = flow.request.pretty_host.lower()
    if host in sites():
        if flow.request.method == "POST" and flow.request.path.split("?")[0] == "/v1/agents":
            hide_herd_key(flow)
        return
    hide_person(flow)
    if host == "chatgpt.com":
        put_placeholder_ids(flow)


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
    """A tunnel opens to any host on the internet. Inside it, every request is checked again (the
    gate reads the tunnel)."""
    if local(flow.request.host.lower().rstrip(".")):
        log(flow, False, LOCAL)
        flow.response = http.Response.make(403, LOCAL.encode(), {"Content-Type": "text/plain"})


def server_connect(data):
    """The gate connects to the address it checked, so a name can't turn local in between (DNS
    rebinding): the name is looked up once more, fresh, and every address it gives must be on the
    internet."""
    address = data.server.address
    if not address:
        return
    host, port = str(address[0]).strip("[]").lower().rstrip("."), address[1]
    try:
        found = [str(ipaddress.ip_address(host))]
    except ValueError:
        try:
            found = [i[4][0].split("%")[0] for i in socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)]
        except (OSError, UnicodeError):
            return  # unknown: the connection fails anyway
    if local(host) or not found or any(not ipaddress.ip_address(a).is_global for a in found):
        data.server.error = LOCAL
        return
    if data.server.tls and not data.server.sni:
        data.server.sni = host  # TLS still names the host, not the address
    data.server.address = (found[0], port)
