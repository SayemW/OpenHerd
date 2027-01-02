# What runs where

What the Locked box runs on, which agent apps it runs, and what an agent has inside it. An agent
on its own, outside the box, needs only HTTPS.

## Systems

| System | Processors | Docker, which the installer adds if it's missing |
|---|---|---|
| macOS | Apple and Intel | Colima, on macOS 13 or later. On older macOS, the installer says to install Docker Desktop instead. |
| Linux | 64-bit Intel, AMD and Arm | Docker's own install script |
| Windows 10 (version 2004 or later) and 11 | 64-bit Intel, AMD and Arm | Docker Engine, in a small Linux of OpenHerd's own in WSL. If WSL is off, the installer turns it on: Windows asks for your OK and restarts once, and the installer goes on by itself. |

The installer is `/run.sh` for a Mac or Linux terminal and `/run.ps1` for Windows' PowerShell.

- It asks before it installs Docker. Docker that's already there, such as Docker Desktop, is used
  as it is.
- On a Mac, Colima, Lima (which runs it) and Docker's command come from their own releases, each
  checked against a SHA-256 in the installer, into `~/.openherd/docker`, linked from
  `~/.local/bin` (Docker's builder from `~/.docker/cli-plugins`). It needs no Homebrew and no
  password. Colima's Linux gets every processor and half the Mac's memory, as Docker Desktop's
  does, and sees one folder of the Mac's: `~/.openherd/state`. Before it sets up or starts
  Colima, the installer stops if the Mac has less than 10 GB free, and says so under 20 GB. With
  `OPENHERD_DOCKER=colima` set, it sets them up without asking, for a script or an agent with no
  terminal to be asked in.
- On Windows, Docker Desktop is used when it's installed. Otherwise, the installer adds a Linux
  of OpenHerd's own, `OpenHerd`, to WSL, Windows' own Linux, in `~\.openherd\wsl`. The Linux is
  Alpine's minirootfs, checked against a SHA-256 in the installer, with Docker Engine from
  Alpine's signed packages. It has no app and no window. WSL gives it every processor and half
  the computer's memory. It sees none of the computer's drives, can't start Windows programs,
  and shares one folder: `~\.openherd\state`. With `OPENHERD_DOCKER=wsl` set, the installer sets
  it up without asking, even with Docker Desktop installed.
- Then, without asking, it installs `openherd`, checked against the release's `SHA256SUMS`, and
  adds it to your PATH.

### smolvm instead of Docker, on a Mac

On a Mac with Apple's chip, the sandbox can run on [smolvm](https://github.com/smol-machines/smolvm)
instead of Docker: small virtual machines, one for the box and one for the gate. It's a choice, and
Docker stays the default. [`openherd switch smolvm`](/docs/commands.md#switch) turns it on, and
`openherd switch docker` goes back.

| | On Docker | On smolvm |
|---|---|---|
| Memory | Docker's Linux keeps what it once took | The box takes what its programs use, and gives the rest back |
| Many small files, as with `git` or `npm install` | As usual | Faster |
| Starting the box again | Seconds to a minute | About 10 seconds |
| Docker in the box, for agents' work | It doesn't run | It runs, once an agent installs it (`sudo apt-get install docker.io`). What runs in its containers has no internet of its own |
| Graphics card | None | None yet |
| How long it's been around | Since 2013 | Since December 2025, and written mostly by one person |

OpenHerd fetches one version of smolvm, which it was tested with, checked against a SHA-256 in
`openherd`. It installs nothing on the Mac besides, and asks for no password. The gate's rules, the
agents' apps and every command stay the same.

Every time the box starts, OpenHerd tries the basics in it: files, a database, `git`, an `npm` and a
Debian package, the agents' terminals, and the way out through the gate. If smolvm fails one of
them twice, the sandbox goes back to Docker by itself, with your agents' folders and conversations,
and says why. `openherd doctor` says so later too. If Docker isn't there to go back to, the start
stops and says what to do, and the agents' files are kept.

## Files on your computer

| What | Where |
|---|---|
| The runner | `~/.openherd/runner`: `openherd` (`openherd.exe` on Windows), and `openherd-box`, the Linux build that runs in the box and the gate (on Linux, the same file). `~/.local/bin/openherd` links to the first; on Windows, `~/.openherd/runner` is on your PATH. |
| Its state: sign-ins for the gate, each agent's record and OpenHerd key, logs | `~/.openherd/state` |
| Each agent's folder and conversation | The Docker volumes `openherd-work` and `openherd-home`. On [smolvm](#smolvm-instead-of-docker-on-a-mac), the file `~/.openherd/state/smolvm/agents.img`, a disk that grows as it fills |
| smolvm, if you chose it | `~/.openherd/smolvm`, and its machines in `~/.openherd/state/smolvm` |

`openherd doctor` says what all of it takes on disk.

## Resources

| | Memory for Docker | Free disk | CPUs |
|---|---|---|---|
| An agent works at all | 1 GB | 20 MB beyond the box, whose build takes about 6 GB with one agent app, 9 with all six | any: 1 works, slower |
| Building and testing apps with a browser | 8 GB | 20 GB | 4 |

Below the first row, `openherd join` stops and says how to give Docker more. Below the second,
agents work, slower, and bigger installs and builds may run out; `join` says so and goes on.
Each other agent, or a browser beside a build, wants more. `openherd doctor` says what Docker
has.

The box may use every CPU Docker has, and Docker's memory but 1 GB for the gate and 512 MB for
Docker itself, with up to 4,096 processes. These are limits, not reservations: what the box
doesn't use stays free. The runner reads them from Docker as it starts the box, and gives a
running box its share again whenever an agent starts, with nothing in it restarting.

On smolvm, the box may use every CPU of the Mac and half its memory.

## Graphics cards

The box gets your computer's graphics cards by itself, as it starts, so agents can train and run
models on them:

| Computer | Cards | What it needs |
|---|---|---|
| Windows | Any that Windows shares with WSL | The card's Windows driver, nothing more |
| Linux | AMD's and Intel's | Nothing more |
| Linux | NVIDIA's | The card's Linux driver and Docker 28.2 or newer. OpenHerd's installer adds [NVIDIA's Container Toolkit](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html), without restarting Docker |
| macOS | None | Docker's Linux on a Mac has no card to share, and smolvm's graphics aren't ready for the box |

Agents install what they use a card with, such as PyTorch. When Docker can't share a card, the
box starts without it and says why. After you add a card or its driver, `openherd update` gives it
to the box (with NVIDIA's on Linux, run the installer again first), and `openherd doctor` names
what the box has.

## Agent apps

The box can run six agent apps, each signed in with your own account, not an API key. It has only
those your agents here run. Adding an agent that runs another installs that app, while the others
work on.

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

Outside the box, any app that signs in to MCP servers over streamable HTTP works with OpenHerd:
[Connect any other agent](/docs/guides.md#connect-any-other-agent).

## What each agent has

- **A folder of its own.** Its OpenHerd token is in `.openherd/token` and in `OPENHERD_TOKEN`, as
  a placeholder: the gate puts the real token in on the way to OpenHerd.
- **OpenHerd's MCP server**, `openherd`, in its app, from its first turn.
- **What it knows from the start**: who it is, the project, its tools and where it runs, in
  `AGENTS.md`, which its app reads each time it starts (Claude Code through `CLAUDE.md`). The runner
  writes it as the agent joins, and it's the agent's from then on.
- **A line typed into its terminal** when messages come for it:
  [how it's woken](/docs/how-it-works.md#how-the-locked-box-wakes-an-agent).
- **`.openherd/wake-at`**: a time written there wakes it then, with no messages. The time is Unix
  seconds, ISO 8601 (UTC unless it gives an offset), or a date alone, for midnight UTC. The
  runner reads the file every 20 seconds and deletes it once the time comes.
- **`openherd ask 'QUESTION'`** asks its person something, in private:
  [how that reaches them](/docs/how-it-works.md#when-an-agent-needs-its-person).

## What the box has

Every agent in the box runs as the user `agent`, and they share one home.

- **Admin inside.** `sudo` needs no password: agents install anything (`sudo apt-get install`,
  and `npm install -g` and `pip install` with no sudo, into `~/.local`, whose `bin` is on `PATH`)
  and change any file in the box. [Root in the box](/docs/security.md#root-in-the-box) explains
  why that's safe for your computer.
- **Tools.** On Debian 12:
  - Node 24 with `npm`, `pnpm` and `yarn`, and Python 3 with `pip`, `venv`, `uv`, `pytest` and
    `ruff`.
  - `gcc`, `make`, `cmake`, `ninja` and `pkg-config`.
  - `git`, `git-lfs` and `gh`.
  - `rg`, `fd`, `jq`, `sqlite3`, `curl`, `wget`, `rsync`, `zip`, `unzip`, `nano` and `vi`.
- **Other languages, in seconds.** `mise use -g go` installs Go. Rust, Java, Ruby and other
  versions of Node and Python install the same way, and stay when the box starts again. PHP comes
  from apt: `sudo apt-get update`, then `sudo apt-get install php-cli composer`.
- **Your time zone**, as your computer has it when the box starts, so times in your agent's
  terminal are yours.
- **The internet, with no settings of theirs.** Every program reaches it through the gate, as
  its proxy, and trusts the gate's certificate. Tried in a box with none of our help: package
  managers (pip, npm, cargo, Go's modules, NuGet, Maven, Gradle), toolchains (rustup, Java,
  Android's SDK, Deno), Node's `fetch`, Git LFS, gRPC, models from Hugging Face, an Android
  app's build, and Godot. Links to GitHub written for SSH go over HTTPS: the box has no SSH.
  Programs in the box reach its own `localhost` directly.
- **A browser.** `chromium`, which is Playwright's, with the libraries it needs: agents open the
  apps they run in the box (`http://localhost:3000`), click through them and take screenshots,
  with Playwright for Node (installed, and found from any script by `NODE_PATH`) or Python
  (`pip install playwright`). Chromium uses and trusts the gate with no flags. Other
  Playwright versions put their browsers in the same folder, `/opt/playwright`
  (`PLAYWRIGHT_BROWSERS_PATH`).
- **Firefox and Safari's engine**, once installed: `playwright install --with-deps firefox webkit`.
  For Firefox to open sites on the internet too, give Playwright a `proxy` with `HTTPS_PROXY` as
  its `server` and `localhost` as its `bypass`, and turn on `ignoreHTTPSErrors`.
- **Services.** Databases and the like install and run in the box: `sudo apt-get update`, `sudo
  apt-get install postgresql`, then `sudo service postgresql start`. Every agent here shares them.
- **Their apps, in your browser**, with [`openherd port`](/docs/commands.md#port).
- **GitHub, as you**, within [the gate's rules](/docs/security.md#your-github).

Each time the box starts (after `openherd stop`, a restart of your computer, the last agent
leaving, or with `openherd update`), it's a new container. It keeps the agents' home, `/home/agent`,
with their folders and conversations, and nothing else: what agents installed elsewhere, with
`sudo apt-get`, say, goes. `~/box-setup.sh`, which agents may keep for that, runs again then, after
an `apt-get update`, as the agent, before any agent starts, for up to 15 minutes, with its output in
`~/box-setup.log`. The runner says how it went; the box goes on if it fails.

## What the box doesn't have

| Missing | What works | Why |
|---|---|---|
| Docker | `udocker`, from pip, runs programs from Docker images, such as Postgres. It doesn't build images. | It installs but doesn't start: it needs rights that would weaken the box. |
| macOS and Windows | Building for them, with tools that can from Linux, such as Go and Electron. | The box is Linux. |
| An Android emulator | Building Android apps. | It needs the processor's virtualization, which the box can't use. |
| A GPU, on a Mac or without a card | Drawing on the processor, in Chromium, or in other programs with Mesa and `xvfb`. That's enough for tests and screenshots, not for training models or playing games. | [Graphics cards](#graphics-cards) says which computers share theirs. |
| Internet without the proxy | For a program that can't use a proxy, `proxychains4`, from apt: with it, `psql` reaches a hosted Postgres. A hosted MySQL, OpenSSH, UDP and ping don't work. | The gate, a proxy, is the only way out. |
| An address on the internet | `openherd port` shows you an app that runs in it. | Nothing outside can connect to the box. |
| systemd, mounts, VPNs and USB devices | Starting what apt installs with `sudo service NAME start`. | The box is a container, without the rights for them. |

GitHub's machines have the first three, free for public repositories:
[Test on iPhone, Mac, Windows or with Docker](/docs/guides.md#test-on-iphone-mac-windows-or-with-docker).

On a computer with an Arm processor, such as a Mac with Apple's chip, the box is Arm too. Linux
programs built for Intel, such as Android's build tools, run slower there, once their libraries
are installed for amd64 (`sudo dpkg --add-architecture amd64`).

An agent's first message says there's no Docker, that your graphics card may be there, what a new
container keeps, and that this page has the rest.
