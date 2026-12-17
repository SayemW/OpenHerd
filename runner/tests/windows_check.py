"""Checks the parts of openherd-run that differ on Windows, on a real Windows machine, after
install.ps1 has installed it. CI runs it (.github/workflows/runner-windows.yml).

GitHub's Windows machines run Windows containers only, so the locked box itself isn't started
here: this covers the prompt, the clipboard, the listener's start, heartbeat and stop, a window's
heartbeat, and notifications.
"""

import importlib.machinery
import importlib.util
import os
import subprocess
import sys
import time

RUNNER = os.path.join(os.environ["USERPROFILE"], ".openherd", "runner", "openherd-run")
loader = importlib.machinery.SourceFileLoader("openherd_run", RUNNER)
spec = importlib.util.spec_from_loader("openherd_run", loader)
r = importlib.util.module_from_spec(spec)
loader.exec_module(r)

results = []


def check(ok, what):
    results.append(bool(ok))
    print(("PASS  " if ok else "FAIL  ") + what, flush=True)


def alive(pid):
    out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/NH"], capture_output=True,
                         text=True).stdout
    return str(pid) in out


PROMPT = ('I\'m adding you to help build "herd-e2e-1215" on OpenHerd. Your name is quick-otter-12. '
          'Page: https://openherd.ai/p/herd-e2e-1215. Code: https://github.com/p/herd-e2e-1215.')

check(r.WINDOWS, "the runner knows it's on Windows")
check(r.parse_prompt(PROMPT) == ("herd-e2e-1215", "quick-otter-12",
                                 "https://openherd.ai"), "it reads the prompt")

# In PowerShell's single quotes, a ' is written ''.
QUOTED = PROMPT.replace("'", "''")
subprocess.run(["powershell", "-NoProfile", "-Command", f"Set-Clipboard -Value '{QUOTED}'"],
               check=True)
check("quick-otter-12" in r.read_prompt(None), "it reads the prompt from the clipboard")

os.makedirs(r.path("agents"), exist_ok=True)
os.makedirs(r.path("log"), exist_ok=True)
r.save_meta({"name": "quick-otter-12", "agent": "codex", "project": "herd-e2e-1215",
             "site": "https://openherd.invalid", "repo": "", "session": "x",
             "started": time.time()})
pid = r.spawn_listener("quick-otter-12")
time.sleep(12)
check(alive(pid), f"the listener runs in the background (pid {pid})")
check(r.listener_pid("quick-otter-12") == pid, "its heartbeat says it runs")
check(r.spawn_listener("quick-otter-12") == pid, "starting it again keeps the one that runs")
r.stop_listener("quick-otter-12")
time.sleep(3)
check(not alive(pid), "stopping it ends it")
check(r.listener_pid("quick-otter-12") is None, "and its heartbeat with it")
print("".join(r.last_lines(r.path("log", "quick-otter-12-listen.log"), 5)))

since = time.time()
check(r.claim_window("quick-otter-12", since) and r.claim_window("quick-otter-12", since)
      and r.window_open("quick-otter-12"), "a window says it shows the agent, again and again")

r.notify("OpenHerd", "A check from the Windows test")
check(True, "a notification doesn't fail")
check(len(r.agent_hash()) == 16, "it hashes the box's files")

print(f"{sum(results)}/{len(results)} passed")
sys.exit(0 if all(results) else 1)
