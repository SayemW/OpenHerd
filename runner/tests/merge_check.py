"""Checks openherd-run's side of letting agents merge pull requests, with no Docker and nothing
sent anywhere (GitHub's answers are made up here): the question at start, what policy.json
keeps, the fact in the agent's first prompt, and `openherd-run merge`. CI runs it
(.github/workflows/runner-windows.yml); run it anywhere with `python3 runner/tests/merge_check.py`.
"""

import builtins
import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import tempfile
import urllib.error

os.environ["OPENHERD_RUN_HOME"] = tempfile.mkdtemp(prefix="merge-check-")
RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)
os.makedirs(r.path("agents"), exist_ok=True)

results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


REPO, OTHER, NEW = "Owner/Project", "Other/Two", "New/Three"
FACT = (f"You can merge pull requests in {REPO}: `gh api -X PUT repos/{REPO}/pulls/NUMBER/merge` "
        "(`gh pr merge` uses GraphQL, which is closed).")
r.gh_token = lambda: "gh-test-token"  # made up
r.running = lambda _: False  # no box: nothing is typed anywhere
asked = []


class Answer(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def github_says(answer):
    def urlopen(req, timeout=None):
        asked.append((req.full_url, req.get_header("Authorization")))
        if isinstance(answer, Exception):
            raise answer
        return Answer(json.dumps(answer).encode())
    r.urllib.request.urlopen = urlopen


def can_push_says(answer):
    github_says(answer)
    return r.can_push(REPO)


check(can_push_says({"permissions": {"push": True}}) is True, "write access: push")
check(can_push_says({"permissions": {"push": False, "maintain": True}}) is True,
      "write access: maintain")
check(can_push_says({"permissions": {"push": False, "admin": True}}) is True, "write access: admin")
check(can_push_says({"permissions": {"pull": True, "push": False}}) is False,
      "read-only access is not write")
check(can_push_says({}) is False, "no permissions in the answer is not write")
check(can_push_says(urllib.error.HTTPError("u", 404, "Not Found", {}, None)) is False,
      "a repository the account can't see is not write")
check(can_push_says(urllib.error.URLError("offline")) is None, "GitHub unreachable: can't tell")
check(asked[-1] == (f"https://api.github.com/repos/{REPO}", "token gh-test-token"),
      "it asks GitHub about the repository, with the person's sign-in")

questions, answers = [], []
builtins.input = lambda q="": questions.append(q) or answers.pop(0)


def start(repo, tty, can, answer=None):
    r.tty, r.can_push = (lambda: tty), (lambda _: can)
    answers[:] = [answer] if answer is not None else []
    before = len(questions)
    r.ask_merge({"name": "a", "repo": repo, "site": "https://openherd.example"})
    return len(questions) > before


for tty, can, why in ((False, True, "no terminal"), (True, False, "no write access"),
                      (True, None, "GitHub unreachable")):
    check(not start(REPO, tty, can) and "merge" not in r.policy(), f"{why}: no question, nothing kept")
check(start(REPO, True, True, "y") and r.policy().get("merge") == {"owner/project": True},
      "write access: asked, and yes is kept")
check(questions[-1] == f"Your GitHub account can merge pull requests in {REPO}. Let your agents "
      "merge them too? [y/N] ", "the question")
check(not start(REPO, True, True, "n"), "asked once per repository")
check(start(OTHER, True, True, "") and r.policy()["merge"].get("other/two") is False, "no by default")

r.write_policy()
r.write_policy({"repo": NEW, "site": "https://openherd.example"})
r.write_policy(accounts=True)
check(r.policy().get("merge") == {"owner/project": True, "other/two": False},
      "later policy writes keep the answers")

BOX = ("GraphQL is closed). You have my OK to push branches of your own and open pull requests. "
       "When messages come")
check(r.with_merge(BOX, REPO) == BOX.replace("requests. When", f"requests. {FACT} When"),
      "the fact goes right after the OK to push")
check(r.with_merge("A prompt.\n", REPO) == f"A prompt.\n\n{FACT}", "or in its own paragraph")
check(all(r.with_merge(BOX, repo) == BOX for repo in (OTHER, NEW, "")),
      "no fact where merging is off, unanswered, or there's no repository")


def run(*args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        try:
            r.merge(list(args))
        except SystemExit as e:
            return f"{out.getvalue()}{e.code}"
    return out.getvalue()


for name, repo in (("a", REPO), ("b", OTHER), ("c", NEW)):
    r.save_meta({"name": name, "repo": repo, "agent": "codex", "site": "https://openherd.example"})
shown = run()
check(f"{REPO}: your agents may merge" in shown and f"{OTHER}: your agents may not" in shown
      and "(not asked yet)" in shown, "`merge` shows each repository's setting")
check("Which repository?" in run("on"), "several repositories: it asks which")
check("None of your agents works on no/such" in run("on", "no/such"), "a repository no agent works on")
r.can_push = lambda _: False
check("can't merge pull requests" in run("on", OTHER) and not r.merge_setting()["other/two"],
      "on: refused without write access")
r.can_push = lambda _: None
check("Couldn't ask GitHub" in run("on", OTHER), "on: refused when GitHub can't say")
r.can_push = lambda _: True
said = run("on", "other/two")
check(r.merge_setting()["other/two"] is True and "may now merge" in said,
      "on: kept, the name in any case")
check(f"openherd-run say --name b '[OpenHerd runner] You can merge pull requests in {OTHER}" in said
      and "--name a" not in said, "on: how to tell that repository's agent, when it can't be typed now")
check("already on" in run("on", OTHER), "on again: nothing changes")
check("--name c" not in run("off", NEW) and r.merge_setting()["new/three"] is False,
      "off where it never was on: kept, and the agent isn't told")

typed = []
r.running, r.look = (lambda _: True), (lambda _: ("> ", 10 ** 9))  # an agent that waits
r.type_in = lambda name, text: typed.append((name, text))
said = run("off", OTHER)
check(typed == [("b", f"[OpenHerd runner] You can't merge pull requests in {OTHER} anymore: the gate "
                      "refuses it.")] and not r.merge_setting()["other/two"],
      "off: the waiting agent of that repository is told, in one line")
check(r.merging(r.write_policy()) == "on in owner/project", "status shows where it's on")

print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
raise SystemExit(0 if all(results) else 1)
