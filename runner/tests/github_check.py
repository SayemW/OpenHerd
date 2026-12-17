"""Checks what the gate does with GitHub, and that openherd-run has no merge switch left, with no
Docker and nothing sent anywhere (GitHub's answers about forks are made up here). The person's
GitHub key goes only to the projects' repositories and their forks of them; there the gate adds
no rules of its own (the repository's GitHub settings decide), and everywhere else GitHub is
public and read-only. CI runs it (.github/workflows/runner-windows.yml); run it anywhere with
`python3 runner/tests/github_check.py`.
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
with open(os.path.join(gate.SECRETS, "github_token"), "w") as f:
    f.write("gh-test-token")  # made up

REPO = "owner/project"
FORKS = {"me/project": {"fork": True, "parent": {"full_name": REPO}, "permissions": {"push": True}},
         "stranger/project": {"fork": True, "parent": {"full_name": REPO}, "permissions": {"push": False}}}


class Answer(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def fake_urlopen(req, timeout=None):
    url = req.full_url if hasattr(req, "full_url") else req
    name = url.removeprefix("https://api.github.com/repos/")
    if name in FORKS:
        return Answer(json.dumps(FORKS[name]).encode())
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
        self.method, self.host, self.port = method, u.hostname, 443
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
    allows(f"{where}: change its settings", "PATCH", f"https://api.github.com/repos/{name}")
    allows(f"{where}: merge a pull request", "PUT", f"https://api.github.com/repos/{name}/pulls/1/merge")
    allows(f"{where}: write a file to main", "PUT", f"https://api.github.com/repos/{name}/contents/x.txt")
allows("the project's repository: fork it", "POST", f"https://api.github.com/repos/{REPO}/forks")
allows("the project's repository: open a pull request", "POST", f"https://api.github.com/repos/{REPO}/pulls")
allows("the project's repository: clone", "GET",
       f"https://github.com/{REPO}.git/info/refs?service=git-upload-pack")

allows("another repository: read", "GET", "https://api.github.com/repos/octocat/hello-world", key=False)
allows("another repository: clone", "GET",
       "https://github.com/octocat/hello-world.git/info/refs?service=git-upload-pack", key=False)
for method in ("POST", "PUT", "PATCH", "DELETE"):
    refuses(f"another repository: {method}", method, "https://api.github.com/repos/octocat/hello-world/issues")
refuses("another repository: push", "POST", "https://github.com/octocat/hello-world.git/git-receive-pack",
        PUSH % b"feature")
refuses("a stranger's fork of the project: push", "POST",
        "https://github.com/stranger/project.git/git-receive-pack", PUSH % b"feature")
refuses("create a repository", "POST", "https://api.github.com/user/repos")
refuses("GraphQL (it can't be kept to one repository)", "POST", "https://api.github.com/graphql")

set_policy(merge={REPO: False}, protect=["main"])  # an older runner's policy: no longer read
allows("an older policy's merge and protect: ignored, merge", "PUT",
       f"https://api.github.com/repos/{REPO}/pulls/1/merge")
allows("an older policy's merge and protect: ignored, push to main", "POST",
       f"https://github.com/{REPO}.git/git-receive-pack", PUSH % b"main")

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
      "a policy write drops the old merge and protect keys, and keeps accounts")
code = None
with contextlib.redirect_stdout(io.StringIO()):
    try:
        r.main(["merge", "on"])
    except SystemExit as e:
        code = e.code
check(code == r.__doc__, "`openherd-run merge` is no command: it shows the help")

print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
