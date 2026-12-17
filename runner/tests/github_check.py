"""Checks what the gate does with GitHub, and openherd-run's GitHub sign-in, with no Docker and
nothing sent anywhere (GitHub's answers are made up here). The person's GitHub sign-in reaches
public repositories only (OpenHerd's GitHub app asks for `public_repo`). With it an agent reads
anything; changes code only in the projects' repositories and the person's own forks; elsewhere
only talks (forks, pull requests, issues, comments, reviews, reactions); and changes no
repository's settings anywhere (access, keys, webhooks, branch rules, secrets, transfer). CI runs it
(.github/workflows/runner-windows.yml); run it anywhere with `python3 runner/tests/github_check.py`.
"""

import builtins
import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import sys
import tempfile
import types
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
TMP = tempfile.mkdtemp(prefix="github-check-")
os.environ["OPENHERD_RUN_HOME"] = os.path.join(TMP, "home")
results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


# ---- The gate, without mitmproxy: a stand-in for the one module it imports ----------------------

class Response:
    def __init__(self, status, content, headers):
        self.status_code, self.content, self.headers = status, content, headers

    @staticmethod
    def make(status, content=b"", headers=None):
        return Response(status, content, headers or {})


mitm = types.ModuleType("mitmproxy")
mitm.http = types.ModuleType("mitmproxy.http")
mitm.http.Response, mitm.http.HTTPFlow = Response, object
sys.modules.update({"mitmproxy": mitm, "mitmproxy.http": mitm.http})

for d in ("gate/log", "gate/keys", "secrets"):
    os.makedirs(os.path.join(TMP, d), exist_ok=True)
real_open = builtins.open


def into_tmp(file, *args, **kw):  # the gate opens /gate/... as it loads
    if isinstance(file, str) and file.startswith(("/gate/", "/secrets/")):
        file = os.path.join(TMP, file.lstrip("/"))
    return real_open(file, *args, **kw)


builtins.open = into_tmp
sys.path.insert(0, os.path.join(HERE, "..", "gate"))
try:
    import gate  # noqa: E402
finally:
    builtins.open = real_open
gate.POLICY_FILE = os.path.join(TMP, "gate", "policy.json")
gate.SECRETS, gate.KEYS = os.path.join(TMP, "secrets"), os.path.join(TMP, "gate", "keys")
gate.local = lambda host: False  # no DNS: these hosts are GitHub's
with open(os.path.join(gate.SECRETS, "github_login.json"), "w") as f:
    json.dump({"key": "gh-test-token", "login": "Me", "client_id": "test-app"}, f)  # made up

REPO = "owner/project"
FORKS = {"me/project": {"fork": True}, "me/hello-world": {"fork": True}, "me/mine": {"fork": False},
         "stranger/project": {"fork": True}}
TOKEN_URL = "https://github.com/login/oauth/access_token"
REFRESHED = {"access_token": "gh-test-token-2", "refresh_token": "refresh-2", "expires_in": 28800}


class Answer(io.BytesIO):
    headers = {}

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def fake_urlopen(req, timeout=None):
    url = req.full_url if hasattr(req, "full_url") else req
    name = url.removeprefix("https://api.github.com/repos/")
    if name in FORKS:
        return Answer(json.dumps(FORKS[name]).encode())
    if url == TOKEN_URL:
        return Answer(json.dumps(REFRESHED).encode())
    raise OSError("no network in this check")


gate.urllib.request.urlopen = fake_urlopen
writes = iter(range(10 ** 6))


def set_policy(**more):
    with open(gate.POLICY_FILE, "w") as f:  # each a new size, so the gate reads it again
        json.dump({"repos": [REPO], "sites": ["openherd.example"], "accounts": False,
                   "pad": "x" * next(writes), **more}, f)


class Headers(dict):
    def __init__(self, items):
        super().__init__({k.lower(): v for k, v in items.items()})

    def get(self, k, default=None):
        return super().get(k.lower(), default)

    def pop(self, k, *default):
        return super().pop(k.lower(), *default)

    def __setitem__(self, k, v):
        super().__setitem__(k.lower(), v)


class Request:
    def __init__(self, method, url, body=b""):
        u = urllib.parse.urlsplit(url)
        self.method, self.host, self.port, self.scheme = method, u.hostname, 443, u.scheme
        self.pretty_host = u.hostname
        self.path = u.path + (f"?{u.query}" if u.query else "")
        self.query = dict(urllib.parse.parse_qsl(u.query))
        self.headers = Headers({"Host": u.hostname, "Authorization": "token openherd-gate-adds-the-real-key"})
        self.body = body

    def get_content(self, strict=False):
        return self.body


def decide(method, url, body=b""):
    flow = types.SimpleNamespace(request=Request(method, url, body), response=None)
    ok, why = gate.decide(flow)
    return ok, why, flow.request.headers.get("Authorization", "")


def allows(what, method, url, body=b"", key=True):
    ok, why, auth = decide(method, url, body)
    keyed = "gh-test-token" in auth or auth.startswith("Basic ")
    check(ok and keyed == key, f"{what}: allowed, {'with' if key else 'without'} the person's key"
          + ("" if ok else f" (refused: {why})"))


def refuses(what, method, url, body=b""):
    ok, why, _ = decide(method, url, body)
    check(not ok, f"{what}: refused" + (f" ({why})" if not ok else ""))


PUSH = (b"00760000000000000000000000000000000000000000 1111111111111111111111111111111111111111 "
        b"refs/heads/%s\x00 report-status\n0000")
set_policy()
for name, where in ((REPO, "the project's repository"), ("me/project", "my fork of it")):
    allows(f"{where}: push to main", "POST", f"https://github.com/{name}.git/git-receive-pack",
           PUSH % b"main")
    allows(f"{where}: push a branch", "POST", f"https://github.com/{name}.git/git-receive-pack",
           PUSH % b"feature")
    allows(f"{where}: delete a branch", "DELETE",
           f"https://api.github.com/repos/{name}/git/refs/heads/feature")
    for method, tail in (("PATCH", ""), ("DELETE", ""), ("PATCH", "/"), ("PUT", "/collaborators/x"),
                         ("PUT", "/Collaborators/x"), ("PUT", "/%63ollaborators/x"),
                         ("POST", "/hooks"), ("DELETE", "/branches/main/protection"),
                         ("DELETE", "/branches/feature/x/protection"), ("POST", "/rulesets"),
                         ("PUT", "/actions/secrets/X"), ("POST", "/transfer"), ("POST", "/keys"),
                         ("PUT", "/branches/main/protection/required_status_checks")):
        refuses(f"{where}: {method} its settings {tail or '/'}", method,
                f"https://api.github.com/repos/{name}{tail}")
    refuses(f"{where}: a settings path dressed up with ./", "PUT",
            f"https://api.github.com/repos/{name}/./collaborators/x")
    allows(f"{where}: read its webhooks (it's the person's own)", "GET",
           f"https://api.github.com/repos/{name}/hooks")
    allows(f"{where}: merge a pull request", "PUT", f"https://api.github.com/repos/{name}/pulls/1/merge")
    allows(f"{where}: write a file to main", "PUT", f"https://api.github.com/repos/{name}/contents/x.txt")
allows("the project's repository: fork it", "POST", f"https://api.github.com/repos/{REPO}/forks")
allows("the project's repository: open a pull request", "POST", f"https://api.github.com/repos/{REPO}/pulls")
allows("the project's repository: clone", "GET",
       f"https://github.com/{REPO}.git/info/refs?service=git-upload-pack")

allows("my fork of another repository: push a branch", "POST",
       "https://github.com/me/hello-world.git/git-receive-pack", PUSH % b"feature")

OTHER = "https://api.github.com/repos/octocat/hello-world"
allows("another repository: read, with the key (5,000 an hour, not 60)", "GET", OTHER)
allows("another repository: search its code", "GET", "https://api.github.com/search/code?q=x+repo:octocat/hello-world")
allows("another repository: compare branches", "GET", f"{OTHER}/compare/main...me:feature")
refuses("a path with .. in it", "GET", f"{OTHER}/../../me/mine/hooks")
allows("my own repository: its webhooks are read as anyone reads them", "GET",
       "https://api.github.com/repos/me/mine/hooks", key=False)
allows("another repository: clone", "GET",
       "https://github.com/octocat/hello-world.git/info/refs?service=git-upload-pack", key=False)
for what, tail in (("fork it", "forks"), ("open a pull request", "pulls"), ("open an issue", "issues"),
                   ("comment on an issue or pull request", "issues/7/comments"),
                   ("comment on a pull request's code", "pulls/7/comments"),
                   ("review a pull request", "pulls/7/reviews"), ("react", "issues/7/reactions"),
                   ("ask for a reviewer", "pulls/7/requested_reviewers")):
    allows(f"another repository: {what}", "POST", f"{OTHER}/{tail}")
for what, tail in (("edit its own pull request", "pulls/7"), ("edit its own issue", "issues/7"),
                   ("edit its own comment", "issues/comments/9")):
    allows(f"another repository: {what}", "PATCH", f"{OTHER}/{tail}")
for method, tail in (("PUT", "pulls/7/merge"), ("DELETE", "git/refs/heads/main"),
                     ("PUT", "collaborators/someone"), ("POST", "releases"),
                     ("PATCH", ""), ("PUT", "contents/x.txt"), ("POST", "git/refs")):
    refuses(f"another repository: {method} {tail or 'its settings'}", method, f"{OTHER}/{tail}".rstrip("/"))
refuses("another repository: push", "POST", "https://github.com/octocat/hello-world.git/git-receive-pack",
        PUSH % b"feature")
refuses("my own repository, not a project's or a fork: push", "POST",
        "https://github.com/me/mine.git/git-receive-pack", PUSH % b"main")
refuses("my own repository: change its settings", "PATCH", "https://api.github.com/repos/me/mine")
refuses("my own repository: add a collaborator", "PUT", "https://api.github.com/repos/me/mine/collaborators/x")
allows("my own repository: open an issue", "POST", "https://api.github.com/repos/me/mine/issues")
refuses("a stranger's fork of the project: push", "POST",
        "https://github.com/stranger/project.git/git-receive-pack", PUSH % b"feature")
refuses("create a repository", "POST", "https://api.github.com/user/repos")
GRAPHQL = "https://api.github.com/graphql"


def gql(query):
    return json.dumps({"query": query, "variables": {}}).encode()


for what, query in (
        ("a query (gh pr list, view, checks)", "query PullRequestList($owner: String!) { repository(owner: $owner, name: \"x\") { pullRequests(first: 30) { nodes { number title } } } }"),
        ("an unnamed query", "{ viewer { login } }"),
        ("open a pull request (gh pr create)", "mutation PullRequestCreate($input: CreatePullRequestInput!) { createPullRequest(input: $input) { pullRequest { id url } } }"),
        ("open an issue, with its input written out", "mutation { createIssue(input: {repositoryId: \"R_1\", title: \"a } b\"}) { issue { url } } }"),
        ("comment and react together", "mutation { addComment(input: $a) { clientMutationId } r: addReaction(input: $b) { reaction { content } } }"),
        ("a review (gh pr review)", "mutation PullRequestReviewAdd($input: AddPullRequestReviewInput!) { addPullRequestReview(input: $input) { clientMutationId } }"),
        ("a query that only mentions a merge in a string", "query { search(query: \"mutation { mergePullRequest }\", type: ISSUE, first: 1) { issueCount } }"),
        ("a directive on a mutation's field", "mutation { createIssue(input: $i) @include(if: true) { issue { id } } }")):
    allows(f"GraphQL: {what}", "POST", GRAPHQL, gql(query))
for what, query in (
        ("merge a pull request (gh pr merge)", "mutation { mergePullRequest(input: {pullRequestId: \"P\"}) { clientMutationId } }"),
        ("a merge under another name", "mutation { ok: mergePullRequest(input: $i) { clientMutationId } }"),
        ("a merge next to an issue", "mutation { createIssue(input: $a) { issue { id } } mergePullRequest(input: $b) { clientMutationId } }"),
        ("a merge in a second operation", "query A { viewer { login } } mutation B { mergePullRequest(input: $b) { clientMutationId } }"),
        ("a commit", "mutation { createCommitOnBranch(input: $i) { commit { oid } } }"),
        ("a merge in a fragment", "mutation { ...M } fragment M on Mutation { mergePullRequest(input: $i) { clientMutationId } }"),
        ("a merge in an inline fragment", "mutation { ... on Mutation { mergePullRequest(input: $i) { clientMutationId } } }"),
        ("a branch rule", "mutation { deleteBranchProtectionRule(input: $i) { clientMutationId } }"),
        ("a collaborator", "mutation { updateRepositoryCollaborator(input: $i) { clientMutationId } }"),
        ("a subscription", "subscription { x }"),
        ("a repository's security alerts", "query { repository(owner: \"me\", name: \"mine\") { vulnerabilityAlerts(first: 9) { nodes { id } } } }"),
        ("a document it can't read", "mutation { createIssue(input: $i) { issue { id } }")):
    refuses(f"GraphQL: {what}", "POST", GRAPHQL, gql(query))
refuses("GraphQL: a body that isn't JSON", "POST", GRAPHQL, b"mutation { mergePullRequest }")
refuses("GraphQL: a GET", "GET", GRAPHQL)
refuses("plain HTTP (the key would go out unencrypted)", "GET", f"http://api.github.com/repos/{REPO}")
allows("my account (gh auth status)", "GET", "https://api.github.com/user")

set_policy(accounts=True)
allows("accounts on: GitHub is the same", "GET", OTHER)
refuses("accounts on: still no other changes", "PUT", f"{OTHER}/pulls/7/merge")
refuses("accounts on: still no settings", "PUT", f"https://api.github.com/repos/{REPO}/collaborators/x")
allows("merging a project pull request reaches GitHub", "PUT",
       f"https://api.github.com/repos/{REPO}/pulls/1/merge")
allows("pushing to a project's main reaches GitHub", "POST",
       f"https://github.com/{REPO}.git/git-receive-pack", PUSH % b"main")

# Not signed in to GitHub yet: the project's repository is read as anyone reads it.
os.rename(os.path.join(gate.SECRETS, "github_login.json"), os.path.join(TMP, "away.json"))
ok, _, auth = decide("GET", f"https://api.github.com/repos/{REPO}")
check(ok and not auth, "not signed in: the project's repository is read without the box's placeholder")
os.rename(os.path.join(TMP, "away.json"), os.path.join(gate.SECRETS, "github_login.json"))

# An expiring sign-in (the app's "Expire user access tokens"): refreshed at the gate near its end.
with open(os.path.join(gate.SECRETS, "github_login.json"), "w") as f:
    json.dump({"key": "gh-test-token-1", "login": "me", "client_id": "test-app",
               "refresh_token": "refresh-1", "expires_at": 1}, f)
_, _, auth = decide("GET", f"https://api.github.com/repos/{REPO}")
kept = gate.json_file(gate.KEYS, "github_login.json") or {}
check(auth == "token gh-test-token-2" and kept.get("refresh_token") == "refresh-2",
      "an expired GitHub sign-in is refreshed, and the new refresh token kept at the gate")

# ---- openherd-run: no merge switch --------------------------------------------------------------

RUNNER = os.path.join(HERE, "..", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)
os.makedirs(r.path("agents"), exist_ok=True)
check(not any(hasattr(r, n) for n in ("merge", "ask_merge", "with_merge", "merge_setting")),
      "openherd-run has no merge switch")
check("openherd-run merge" not in r.__doc__, "its help doesn't offer one")
with open(r.path("policy.json"), "w") as f:
    json.dump({"merge": {REPO: True}, "protect": ["main"], "accounts": True}, f)
pol = r.write_policy()
check("merge" not in pol and "protect" not in pol and pol.get("accounts") is True,
      "a policy holds only the repositories, sites and accounts, and keeps accounts")
code = None
with contextlib.redirect_stdout(io.StringIO()):
    try:
        r.main(["merge", "on"])
    except SystemExit as e:
        code = e.code
check(code == r.__doc__, "`openherd-run merge` is no command: it shows the help")


def runs(argv):
    """What `openherd-run ARGV` printed and exited with, and whether it brought the box up."""
    started, out, code = [], io.StringIO(), None
    real_up, r.up = r.up, lambda conf: started.append(conf)
    with contextlib.redirect_stdout(out):
        try:
            r.main(argv)
        except SystemExit as e:
            code = e.code
    r.up = real_up
    return out.getvalue(), code, started


for argv in (["up", "--help"], ["up", "-h"], ["status", "--help"]):
    shown, _, started = runs(argv)
    check(shown.strip() == r.__doc__.strip() and not started, f"`openherd-run {' '.join(argv)}` shows the help, starting nothing")
_, code, started = runs(["up", "--repos", REPO])
check(isinstance(code, str) and not started, "`openherd-run up` refuses an option it doesn't know, starting nothing")
_, _, started = runs(["up", "--repo", REPO])
check(started and started[0]["repo"] == REPO, "`openherd-run up --repo` still brings the box up")


# ---- openherd-run: the GitHub sign-in, with OpenHerd's app --------------------------------------

DEVICE = {"device_code": "dc", "user_code": "ABCD-1234", "verification_uri": "https://github.com/login/device",
          "interval": 5, "expires_in": 900}


def signs_in(scopes, polls):
    answers = iter(polls)

    def urlopen(req, timeout=None):
        url = req.full_url
        if url.endswith("/login/device/code"):
            body = DEVICE
        elif url == TOKEN_URL:
            body = next(answers)
        else:
            a = Answer(json.dumps({"login": "me"}).encode())
            a.headers = {"X-OAuth-Scopes": scopes}
            return a
        return Answer(json.dumps(body).encode())

    r.urllib.request.urlopen, r.time.sleep, r.webbrowser_open = urlopen, lambda s: None, lambda u: None
    r.GITHUB_APP = "test-app"
    for f in (r.path("secrets", r.GITHUB_LOGIN), r.path("keys", r.GITHUB_LOGIN)):
        if os.path.exists(f):
            os.remove(f)
    r.private_dirs()
    out = io.StringIO()
    try:
        with contextlib.redirect_stdout(out):
            r.login_github()
    except SystemExit as e:
        return str(e), out.getvalue()
    return None, out.getvalue()


PENDING, GOT = {"error": "authorization_pending"}, {"access_token": "gho_made_up", "scope": "public_repo"}
problem, said = signs_in("public_repo", [PENDING, {"error": "slow_down", "interval": 10}, GOT])
check(problem is None and "ABCD-1234" in said and r.github_login() == {
    "key": "gho_made_up", "login": "me", "client_id": "test-app"},
    "`login github`: the person enters GitHub's code; the key (public repositories only) is kept for the gate")
problem, _ = signs_in("public_repo, repo", [GOT])
check(problem and r.github_login() == {}, "a key that reaches private repositories is refused, never kept")
problem, _ = signs_in("public_repo, delete_repo, admin:repo_hook", [GOT])
check(problem and "delete_repo" in problem and r.github_login() == {},
      "a key that can do more than public repositories is refused, never kept")
problem, _ = signs_in("", [GOT])
check(problem is None and r.github_login().get("key") == "gho_made_up",
      "a key with no scopes listed (a GitHub App's) is kept")
problem, _ = signs_in("public_repo", [{"error": "access_denied"}])
check(problem and r.github_login() == {}, "a sign-in the person cancels saves nothing")

print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
