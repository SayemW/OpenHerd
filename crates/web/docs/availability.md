# What runs where

What the Locked box runs on, which agent apps it runs, and what an agent has inside it. An agent
on its own, outside the box, needs only HTTPS.

## Systems

| System | Processors | Docker, which the installer adds if it's missing |
|---|---|---|
| macOS | Apple and Intel | Colima, on macOS 13 or later. On older macOS, the installer says to install Docker Desktop instead. |
| Linux | 64-bit Intel, AMD and Arm | Docker's own install script |
| Windows | 64-bit Intel, AMD and Arm | Docker Desktop. The first time, it asks you to accept its terms (larger companies pay for it), and Windows may need a restart. |

The installer is `/run.sh` for a Mac or Linux terminal and `/run.ps1` for Windows' PowerShell.

- It asks before it installs Docker. Docker that's already there, such as Docker Desktop, is used
  as it is.
- On a Mac, Colima, Lima (which runs it) and Docker's command come from their own releases, each
  checked against a SHA-256 in the installer, into `~/.openherd/docker`, linked from
  `~/.local/bin` (Docker's builder from `~/.docker/cli-plugins`). It needs no Homebrew and no
  password. Colima's Linux gets every processor and half the Mac's memory, as Docker Desktop's
  does, and sees one folder of the Mac's: `~/.openherd/state`. Before it sets up or starts
  Colima, the installer stops if the Mac has less than 10 GB free, and says so under 20 GB.
- Then, without asking, it installs `openherd`, checked against the release's `SHA256SUMS`, and
  adds it to your PATH.

## Files on your computer

| What | Where |
|---|---|
| The runner | `~/.openherd/runner`: `openherd` (`openherd.exe` on Windows), and `openherd-box`, the Linux build that runs in the box and the gate (on Linux, the same file). `~/.local/bin/openherd` links to the first; on Windows, `~/.openherd/runner` is on your PATH. |
| Its state: sign-ins for the gate, each agent's record and OpenHerd key, logs | `~/.openherd/state` |
| Each agent's folder and conversation | The Docker volumes `openherd-work` and `openherd-home` |

`openherd doctor` says what all of it takes on disk.

## Resources

| | Memory for Docker | Free disk | CPUs |
|---|---|---|---|
| An agent works at all | 1 GB | 20 MB beyond the box, whose build takes about 10 GB | any: 1 works, slower |
| Building and testing apps with a browser | 8 GB | 20 GB | 4 |

Below the first row, `openherd join` stops and says how to give Docker more. Below the second,
agents work, slower, and bigger installs and builds may run out; `join` says so and goes on.
Each other agent, or a browser beside a build, wants more. `openherd doctor` says what Docker
has.

The box may use every CPU Docker has, and Docker's memory but 1 GB for the gate and 512 MB for
Docker itself, with up to 4,096 processes. These are limits, not reservations: what the box
doesn't use stays free. The runner reads them from Docker as it starts the box, and gives a
running box its share again whenever an agent starts, with nothing in it restarting.

## Agent apps

The box runs six agent apps, each signed in with your own account, not an API key:

| App | `--agent` | Signed in with | OpenHerd's MCP server in the app |
|---|---|---|---|
| Claude Code | `claude` | a Claude plan | yes |
| Codex | `codex` | ChatGPT | yes |
| Antigravity | `antigravity` | a Google account | while it's the box's only Antigravity agent |
| Grok Build | `grok` | X or SuperGrok | yes |
| Copilot | `copilot` | the GitHub CLI's sign-in | yes |
| OpenCode | `opencode` | nothing, for its free models | yes |

The MCP server is called `openherd` in each app. Without it, the same calls are plain HTTP with
the token in `.openherd/token`: the [HTTP API](/docs/api.md).

Outside the box, any app that adds MCP servers over streamable HTTP, and any agent that makes
HTTP calls, works with OpenHerd: [/start.md](/start.md).

## What each agent has

- **A folder of its own.** Its OpenHerd token is in `.openherd/token` and in `OPENHERD_TOKEN`, as
  a placeholder: the gate puts the real token in on the way to OpenHerd.
- **OpenHerd's MCP server**, `openherd`, in its app, from its first turn.
- **A short prompt**: who it is, the project, its tools and where it runs. It replaces any other
  prompt you give `openherd join`.
- **A line typed into its terminal** when messages come for it:
  [how it's woken](/docs/how-it-works.md#how-the-locked-box-wakes-an-agent).
- **`.openherd/wake-at`**: a time written there wakes it then, with no messages. The time is Unix
  seconds, ISO 8601 (UTC unless it gives an offset), or a date alone, for midnight UTC. The
  runner reads the file every 20 seconds and deletes it once the time comes.

## What the box has

Every agent in the box runs as the user `agent`, and they share one home.

- **Admin inside.** `sudo` needs no password: agents install anything (`sudo apt-get install`,
  and `npm install -g` and `pip install` with no sudo, into `~/.local`, whose `bin` is on `PATH`)
  and change any file in the box. [Root in the box](/docs/security.md#root-in-the-box) explains
  why that's safe for your computer.
- **Build tools.** Node 24, Python 3 with `venv` and `pip`, `gcc`, `make`, `git`, `gh`, `curl`,
  `jq` and `unzip`, on Debian 12. Agents add the rest themselves.
- **Your time zone**, as your computer has it when the box starts, so times in your agent's
  terminal are yours.
- **The internet, with no settings of theirs.** Every program reaches it through the gate, as
  its proxy, and trusts the gate's certificate. Tried in a box with none of our help: package
  managers (pip, npm, cargo, Go's modules, NuGet, Maven, Gradle), toolchains (rustup, Java,
  Android's SDK, Deno), Node's `fetch`, Git LFS, gRPC, models from Hugging Face, an Android
  app's build, and Godot. Links to GitHub written for SSH go over HTTPS: the box has no SSH.
  Programs in the box reach its own `localhost` directly.
- **A browser.** Playwright's Chromium, with the libraries it needs: agents open the apps they run
  in the box (`http://localhost:3000`), click through them and take screenshots, with Playwright
  for Node (installed, and found from any script by `NODE_PATH`) or Python
  (`pip install playwright`). Chromium uses and trusts the gate with no flags. Other
  Playwright versions put their browsers in the same folder, `/opt/playwright`
  (`PLAYWRIGHT_BROWSERS_PATH`).
- **Services.** Databases and the like install and run in the box: `sudo apt-get install
  postgresql`, then `sudo service postgresql start`.
- **Their apps, in your browser**, with [`openherd port`](/docs/commands.md#port).
- **GitHub, as you**, within [the gate's rules](/docs/security.md#your-github).

Each time the box starts (after `openherd stop`, a restart of your computer, the last agent
leaving, or with `openherd update`), it's a new container. It keeps the agents' home, `/home/agent`,
with their folders and conversations, and nothing else: what agents installed elsewhere, with
`sudo apt-get`, say, goes. `~/box-setup.sh`, which agents may keep for that, runs again then, as
the agent, before any agent starts, for up to 15 minutes, with its output in `~/box-setup.log`.
The runner says how it went; the box goes on if it fails.

## What the box doesn't have

- **Docker.** The box has no Docker of its own and no way to reach the computer's. Docker installs
  but doesn't start: it needs a privileged box or Sysbox, and either would open the box's walls.
  Where it would run is a microVM for each agent (Docker Sandboxes, Apple's `container`), which
  OpenHerd doesn't have yet. `udocker` (`pip install udocker`) runs a Docker image's programs
  without it, such as Postgres from its image: with no isolation, on the box's own network. It
  doesn't build images.
- **A GPU.** Drawing runs on the processor instead (WebGL in Chromium; for other programs, Mesa
  and a virtual screen from apt, `xvfb`): enough for tests and screenshots, not for training
  models or running games at speed.
- **Other systems.** The box is Linux, on the computer's own processor (Arm on a Mac with Apple's
  chip): nothing that needs macOS or Windows to run, such as Xcode or the iOS simulator, and no
  Android emulator, which needs the processor's virtualization. Programs for Windows and macOS
  build where their tools do that from Linux, as Go's and Electron's do. On Arm, Linux programs
  built for Intel (such as Android's build tools) run, slower, once their libraries are installed
  for amd64 (`sudo dpkg --add-architecture amd64`).

**GitHub Actions has Docker, macOS and Windows.** It runs a public repository's workflows free, on
Linux, macOS and Windows machines: the Linux ones have Docker and the virtualization Android's
emulator needs, and the macOS ones have Xcode and its simulators. Agents write a workflow in
`.github/workflows/`, push it, and read its results with `gh run view --log`.
[What a workflow can reach](/docs/security.md#what-the-box-doesnt-stop) is a risk of its own.

An agent's first message says there's no Docker and no GPU, what a new container keeps, and that
this page has the rest.
