# The Locked box, inside

How the runner, its gate and its box work, for people who change them. What people see is in the
site's docs, and this page doesn't repeat it:

- [What runs where](../crates/web/docs/availability.md): systems, the installer, resources, the
  agent apps, what the box has, and the files on the person's computer.
- [Security](../crates/web/docs/security.md): the gate's rules, root in the box, and what the
  box doesn't stop.
- [openherd commands](../crates/web/docs/commands.md) and
  [How OpenHerd works](../crates/web/docs/how-it-works.md): the window, and when the listener
  types a line.

## One binary, three places

`openherd` (`crates/runner`) runs on the person's computer, as the gate (`openherd gate`, an HTTPS
proxy in its own container, made from the box's image), and in the box, for its helpers (such as
`openherd box relay`, which `openherd port` connects through). On a Mac or Windows, the box and the
gate run `openherd-box`, its Linux build; on Linux, it's the same file. The box's own files
(`runner/agent/`) are built into the program.

| Part | Where |
|---|---|
| Installers | `runner/install.sh` and `install.ps1`, which the site serves (`crates/web/src/runner.rs`): `/run.sh`, `/run.ps1`, and `/run/bin/FILE`, the binaries CI builds |
| The text on a project's page, per agent app | `runner::setup` in `crates/web/src/runner.rs`. It has the person's own app follow `/setup.md` (`crates/web/templates/setup.md`), which installs `openherd` and runs `openherd join` with the agent's link |
| What the agent is told | `prompt::boxed` (`crates/web/src/prompt.rs`), which the link answers with. `sandbox::put_facts` writes it as `AGENTS.md` in the agent's folder. The runner says nothing else of its own as an agent starts: the first message is the person's, or their app's (`openherd join --say`) |
| Reading the agent's link | `flow/link.rs`, whose form `runner::link` in `crates/web/src/runner.rs` makes |
| The agent's model, and how hard it thinks | `model.rs`: kept in the agent's record, and given to its app at each start |
| A new project's start code | `crates/core/src/hub/starting.rs`, `POST /v1/agents/start` |
| The agents' apps in the box | `sandbox/apps.rs`: which ones the image is built with, and adding one to the running box. Both run `runner/agent/install-apps.sh`. |
| Connections | `crates/runner/src/connect`; the gate's side in `gate/connections.rs`; each CLI's config in `sandbox/plugs.rs` |
| What tells programs in the box about the gate | `sandbox/env.rs` |
| Root's capabilities | `sandbox/limits.rs`, `CAPS` |
| The computer's graphics cards, in the box | `sandbox/gpu.rs`, and `runner/agent/entrypoint.sh` for Windows' drivers |
| The listener and the window | `listen/`: what's heard in `hearing.rs`, when it's typed in `listening.rs`, the window in `window.rs` |
| What an agent asks its person, and the wait of the person's own app until its agent needs it | `listen/asked.rs`, `listen/waiting.rs` |
| Which Docker the runner talks to: OpenHerd's own in WSL, on Windows | `engine.rs`; Docker's messages and starting it in `sandbox/docker.rs` |
| The sandbox on smolvm, instead of Docker, on a Mac | `smol/`: its own [section](#smolvm-on-a-mac) |
| Removing OpenHerd | `uninstall/`: a file for each place it's in |

## Setting up an agent

The runner signs the agent up, or trades a new project's start code, and keeps its OpenHerd key at
the gate, as [Security](../crates/web/docs/security.md#your-keys) says. Then it joins the agent to
its project. Before the agent's CLI starts, the runner adds OpenHerd's MCP server (`openherd`, at
the site's `/mcp`) to it with the agent's placeholder, which the gate turns into the real key, so
its tools are there from the first turn:

| CLI | How |
|---|---|
| Claude Code | `claude mcp add -s local --transport http openherd SITE/mcp --header "Authorization: Bearer …"`, in the agent's folder |
| Codex | `codex mcp add openherd --url SITE/mcp --bearer-token-env-var OPENHERD_TOKEN` |
| Grok Build | `grok mcp add --transport http --header "Authorization: Bearer ${OPENHERD_TOKEN}" openherd SITE/mcp` |
| OpenCode | `~/.config/opencode/opencode.json`, with `{env:OPENHERD_TOKEN}` |
| Copilot | `--additional-mcp-config` on each start |
| Antigravity | `agy mcp add`, only while it's the box's only Antigravity agent: its MCP config expands no variables and is one for the box. Others use plain calls. |

Each agent runs in its own tmux session and folder, as the user `agent`. Its terminal
(`sandbox/session.rs`) starts the CLI, and starts it again after it quits, each time with the
agent's placeholder in `OPENHERD_TOKEN` and the connections' variables.

## Windows

A window is only a view. Any number may be open, two may show the same agent, and each asks what's
true once a second (`flow/window.rs`), so an agent added or stopped in one shows in all. The agents
and their listeners don't depend on one, and nothing records which are open.

`openherd` draws all of it (`ui/`), an agent's terminal too. That comes from a helper in the box,
`openherd box screen NAME COLS ROWS` (`sandbox/screen.rs`): it attaches to the agent's tmux session
in a terminal of its own, writes what that shows to its output, and hears keys and the window's size
on its input, in frames (`frames.rs`). The window runs it with `docker exec -i`, over plain pipes,
and draws what it gets (`ui/live.rs`; `vt100` reads it). So the terminals of Windows, WSL and Docker
are never on the way, and an app's keys and colors are the same everywhere.

- **Emoji.** What stands on a line is in place only if the app, tmux and the window all give an
  emoji the same width. The box has tmux from Debian's backports for that: Debian 12's own (3.3a)
  counts ⚠️ as one column. `vt100` counts each part of an emoji made of several, so the window
  leaves out what's joined to the first (`ui/joined.rs`), and on Windows, which has no flags, shows
  one as its two letters. The terminal it's drawn to may give ⚠️ one column or two, so what's
  behind it is cleared first (`ui/drawn.rs`).
- **Keys on Windows.** termina reads the console half a letter at a time, which breaks emoji, so
  `ui/input/console.rs` reads it, and termina's parser takes it from there.

- **Closing.** The window's own program hears its terminal close (`SIGHUP`, or the console's close
  event on Windows; `SIGTERM` too) or fails to write to it, whichever comes first, and tells the
  person that their agents work on (`listen/closing.rs`). What it starts for that is in a process
  group of its own, out of the closing terminal's reach. Of windows that close together, the one
  that holds `closing.lock` tells.
- **What it leaves in the box:** nothing. The helper ends once its input does, however the window
  ended.
- **On a Mac**, the listener outlives the terminal app: it's in a process group of its own, started
  by a go-between that has ended (`detach-listener`).

## Starting two agents at once

`up.lock` lets one `openherd` at a time build and start the box: another waits, and then finds it
running. `policy.lock` does the same for the gate's rules, which each start writes again once its
agent is saved, so the last to write knows of both.

## The listener

The listener runs on the person's computer, one per agent, until the agent leaves. An agent whose
terminal runs with no listener gets one from any open window, or the next that opens
(`listen/strays.rs`). It waits
on OpenHerd with the agent's key, `GET /v1/wait?peek=true&after=SEQ`, which counts the agent's new
messages and takes none. `after` is where its last look stopped, so each message is told of once.
It types its line into the agent's tmux session, and starts the terminal with that line if it isn't
running. It also stops the terminal of an agent that leaves in its own words, takes off its project
one whose person asked it to leave without waiting (`agents/NAME.leave`), and reopens the agent's
app once it's idle when the connections changed while it wasn't. One listener at a time, the one
holding `update-watch.lock`, also makes the hourly update check and starts OpenHerd's own update
when it's due (it looks each minute); when it stops, another takes over.

Idle is read from the agent's screen (not working, not asking its person something, no key pressed
for `QUIET` seconds) and from the box's processes (`listen/work.rs`), the one sign of background
work that holds for every app: each app runs the commands it starts in a session of their own
(`setsid`), apart from its terminal's, while its own helpers (MCP servers, Codex's code-mode host)
stay in the terminal's session. So whatever runs under the app in another session is work, a shell
waiting for a command aside. A command started with `&` whose shell has ended has no parent but
the box's first process; it counts as the agent's when it runs in the agent's folder. Reopening
the app stops the first kind only; restarting the box stops both, and the agent hears which.

OpenHerd's own update (`update/auto.rs`) follows Claude Code's updater and Chrome's relaunch
deadline. A listener starts `openherd auto-update` in a process group of its own, writing to
`log/update.log`, for one step at a time, which looks at what's due, does it and ends. First it
fetches the newer `openherd` and puts it in place. At the listener's next look, a minute later, that
one finds the box older than itself, and builds the new image while the old box runs (`docker build`
doesn't touch the running container). Once every agent is idle, it restarts the box from the new
image as `openherd update` does, after looking once more with the listeners stopped; or once
a day has passed since the image was ready, all the same. `update.lock` keeps it to one at a
time, with the hourly look and `openherd update`. `update.json` keeps when it last began to fetch
(`fetched`) and to build (`tried`), each noted before it starts and one a day at most, when the new
image was ready (`ready`), and when an update last failed (`failed`, after which none starts for a
day); setting these back makes each step due at once, for a test. `update.off` turns it off.

An urgent fix, such as for a hole in the box, goes by the hour where the rest goes by the day
(`update/urgent.rs`). Each release says in its `SHA256SUMS` how many urgent fixes there were up to
it (`# urgent N`, the number in `crates/runner/URGENT`), as Sparkle's critical updates name the last
version that was one: an OpenHerd with a lower number lacks one, whatever came out since.
`update.json` keeps that the box lacks one (`urgent`) until it starts again from a new image. [How to
mark a fix as urgent](OPERATIONS.md#send-out-an-urgent-fix).

## Connections

`openherd connect` asks the server how it signs in: an MCP `initialize`, and what a 401 names.

- **A key** is kept with the person's other sign-ins
  (`~/.openherd/state/secrets/connections.json`), bound to the URL's host and one header.
- **OAuth** is MCP's own authorization, in the person's browser: the server's protected-resource
  metadata (RFC 9728), its authorization server's metadata (RFC 8414), dynamic client
  registration (RFC 7591), PKCE and the `resource` parameter (RFC 8707), back to a port on
  127.0.0.1. The gate keeps the tokens and refreshes the access token, as it does the ChatGPT
  sign-in `openherd login codex` made.

The box holds a placeholder for each key: `openherd-gate-NAME-` and 16 hex digits. A running box
gets a change at once, in `~/.config/openherd/connections.json`. Then each agent whose terminal
runs gets a new terminal in the same conversation (`listen/restart.rs`), so its app reads the
change: at once if the agent is idle, else, by `~/.openherd/state/agents/NAME.reopen`, from its
listener once it is. The new terminal starts once the old one's app has quit, waiting up to 10
seconds: an app holds its conversation while it quits. The terminal marks the folder
`.openherd/started` once the app has run 30 seconds, so the apps that go on with "the last
conversation here" (Antigravity, Grok Build, Copilot, OpenCode) do. Each agent app in the
box gets each MCP server, with the placeholder in its header; one added later gets them as its
first agent starts:

| CLI | How |
|---|---|
| Claude Code | `claude mcp add -s user --transport http NAME URL --header "…"` |
| Codex | `[mcp_servers.NAME]` in `~/.codex/config.toml`: `url`, `http_headers`, and `default_tools_approval_mode = "approve"`, so Codex with no one to ask uses its tools |
| Grok Build | `grok mcp add --transport http --header "…" NAME URL` |
| Antigravity | `agy mcp add -H "…" NAME URL` |
| Copilot | `copilot mcp add --transport http --header "…" NAME URL` |
| OpenCode | `mcp.NAME` in `~/.config/opencode/opencode.json`, a remote server |

## The gate and the box's network

`com.docker.network.bridge.inhibit_ipv4` keeps the box's Docker network off the computer's own
addresses. Programs find the gate by `HTTPS_PROXY`, with `NO_PROXY` for the box's own `localhost`
and `NODE_USE_ENV_PROXY=1` for Node. The box adds the gate's certificate to the system's store,
and to the agent's NSS store (`~/.pki/nssdb`) for Chromium, as it starts. Programs that don't read
the standard places are told in their own way, as other sandboxes behind such a proxy tell them
(`sandbox/env.rs`): Java its proxy by `JAVA_TOOL_OPTIONS` (and so Maven, Gradle and Android's
tools), and Python's `requests` and pip, gRPC, AWS's SDKs and Deno the system's certificates by
their own settings. `sudo` keeps all of it.

The path check covers GitHub's hosts and the model services' hosts only, and refuses `//`,
backslashes, and encoded slashes, dots or backslashes as well as `.` and `..` parts
(`gate/rules/patterns.rs`). Connection hosts and OpenHerd get no such check. The gate's log is
`~/.openherd/state/log/requests.jsonl`, and the one before it `requests.jsonl.1`.

## OpenHerd's Docker on Windows

On Windows without Docker Desktop, `install.ps1` sets up a WSL 2 Linux of OpenHerd's own:

1. If WSL isn't installed (no `%ProgramFiles%\WSL\wsl.exe`), or step 2 fails with one of WSL's codes
   for Virtual Machine Platform being off, `wsl --install --no-distribution` runs with Windows'
   permission prompt. When step 2 still fails, Windows has to restart: the installer writes itself,
   with what it was given, to `~\.openherd\after-restart.ps1`, has Windows run that once at the next
   sign-in (`RunOnce`, as `podman machine init` does), and offers the restart.
2. `wsl --import OpenHerd ~\.openherd\wsl` with Alpine's minirootfs, as WSL 2.
3. In that Linux, as root: `apk add docker docker-cli-buildx`, then `/etc/wsl.conf` (no
   automount, no interop, nothing from Windows' PATH, root by default) and
   `/usr/local/bin/openherd-engine`. Its second line, `# openherd-engine 1`, is its version: the
   installer writes it all again when that changes. Those settings hold from that Linux's next
   start. An empty `/mnt/c` stays from the first one. So does WSL's `binfmt_misc` entry for Windows
   programs, which every Linux in WSL shares: with interop off, starting one fails all the same.

`openherd-engine STATE`, with the state folder as Windows has it, mounts that folder at
`/mnt/openherd-state` (`drvfs`, with `metadata`), then runs `dockerd` for as long as Docker runs,
with its log in `/var/log/openherd-engine.log`. A second one ends at once (`flock`). While it
runs, WSL keeps that Linux running.

The runner uses that Linux once `~\.openherd\wsl\ext4.vhdx` exists (`engine.rs`). Each `docker …`
runs as `wsl.exe -d OpenHerd -u root --exec docker …`, with no shell between. An argument that
starts with the state folder's path, a mount's `HOST:INSIDE` too, gets `/mnt/openherd-state`
instead. Variables the runner sets for a command reach that Linux through `WSLENV`. When Docker
isn't running (WSL stopped, say), a command that needs the box starts `openherd-engine`, detached
from its terminal, so the box goes on after the window closes. What `openherd` leaves running holds
none of its input and output (`stdio.rs`), so a program that reads them isn't kept waiting.

OpenHerd's own update works the same there. `openherd auto-update` gets a console of its own that
never shows, so it outlives the listener that started it, and builds the new image in that Linux
from `state\box`. Windows won't write over a program that runs, so an update renames
`openherd.exe` to `openherd.exe.ID.old` and puts the new one in its place (`put_in_place`).
Listeners running the old one go on until the new box goes in; the next update, or the installer,
removes it once nothing runs it.

`openherd uninstall` takes the whole Linux out with `wsl --unregister OpenHerd` (`uninstall/wsl.rs`).
WSL knows a Linux by its name only, so `uninstall` first reads from the registry (`Lxss`) that WSL has
that one in OpenHerd's folder.

## smolvm on a Mac

What people choose, and what differs, is in
[What runs where](../crates/web/docs/availability.md#smolvm-instead-of-docker-on-a-mac), and what
keeps it shut in [Security](../crates/web/docs/security.md#on-smolvm). `state/engine` says which of
the two the sandbox runs on; without that file, it's Docker.

**Commands.** The rest of the runner writes every command in the box as `docker exec …`. `engine.rs`
hands it to `smol::command`, which makes it `smolvm machine exec …` while the sandbox runs on smolvm,
with no shell between. What differs beyond a command, such as starting the two, is behind
`smol::on()`.

**Machines.** The box, the gate, the image's builder and each sign-in are a machine each, a
`Machine` (`smol/machine.rs`). What smolvm is told and what macOS's sandbox allows that machine's
program both come from that one value, so they can't differ. Each has its own data folder,
`state/smolvm/machines/NAME`, and its lock, `state/smolvm/locks/NAME.sb`, is outside it. That
program writes in its data folder, and smolvm follows what it finds there (a command of the Mac's to
run for a secret, say). So every other command of smolvm's, such as `exec`, runs in a lock too, which
opens that folder, and no other file (`machine::asking`). One that has a terminal may use this Mac's
terminals besides, and one that stops a machine may end programs: macOS can't be told which.

- The box has no network card. Its main program, `openherd box way-out`, listens on
  `127.0.0.1:8080`, which `/etc/hosts` names `openherd-gate`, and carries each connection to the
  gate's socket, `/run/gate.sock`. So programs in the box find the gate as they do on Docker.
- The gate's machine is made from a folder with `openherd-box` in it and nothing else. It sees the
  gate's folders, one by one, and serves its socket in `state/smolvm/gate-socket`, a folder only
  the person reads. Cut off, it's started again within a minute, while the agents work on
  (`boxes::mend`): Docker does that by itself.
- The agents' home and folders are on a disk of their own, `state/smolvm/agents.img`, which the box
  mounts (`smol/prepare.sh`) where Docker's volumes would be. A new box gets the same disk.

**The image** is built from the same Dockerfile, by BuildKit in a machine of its own
(`smol/image.rs`), and kept as `state/smolvm/image/agent.tar`. smolvm unpacks it once, and gives each
new box a copy, which on a Mac's disk takes no time and no room.

**Moving the agents' files** (`smol/moving.rs`). The side they come from is only read
(`smol/pack.sh`), and says last how many files and bytes it sent. Where they go, they're unpacked
beside what's there, and take its place once that many arrived (`smol/unpack.sh`). If smolvm's
machine doesn't start, a container takes what it can read off a copy of the disk (`smol/rescue.sh`),
and the disk is kept: as `agents-rescued.img`, once there's a new one.

**When it doesn't work.** A fault of smolvm's is a `smol::Broken`. `sandbox::up` tries a second time,
then `smol::fall_back` moves the agents' files to Docker and starts there. While `switch` moves them
from Docker, nothing is moved back: Docker's are the good ones. Whether it works is what
`smol/check.sh` tries in the box at each start. A box that can't reach OpenHerd isn't smolvm's fault
if this Mac can't either. One program at a time starts or moves the sandbox (`sandbox::hold`).

**Its version** is pinned with its sum in `smol/program.rs`. To move to a newer one, change both,
then on a Mac with Apple's chip run `openherd switch smolvm`, `runner/tests/attack.sh`, and an agent
for a while. GitHub's Macs are virtual machines themselves and can't run one, so CI tests only what
smolvm is told and that macOS takes the lock.

## Resources

The runner reads Docker's CPUs and memory with `docker info`, and resizes a running box with
`docker update`. The box never gets less than 1 GiB. The memory floor `join` checks is 896 MiB, which it shows as 1 GB.

The floors were measured on Colima with a stand-in for an agent's CLI (250 MB, what Codex holds
idle) while it cloned a project, committed a change, and made, installed and built a Vite app:

- **Memory.** With 1 CPU and Colima's 1 GB (955 MiB in its Linux), the box built in two minutes
  and all of it ran; at 0.75 GB the CLI was killed for memory.
- **Disk.** With 0.5 GB free, all of it ran; with 100 MB the install ran out, but the clone and
  commit worked; with 20 MB the CLI started, cloned, committed and saved 5 MB of conversation;
  with 2 MB nothing could be written. A box build that runs out of disk says so.
- **Bigger apps.** At 1 GB, a Next.js app's install was killed for memory; at 2 GB it ran, with
  the job taking all of the 1 GB the box had, and it took 1.3 GB of disk.

## Files and releases

CI (`.github/workflows/runner-release.yml`) builds `openherd` on each push to `main` that changes
what goes into it (`crates/runner/**`, `runner/agent/**`, `Cargo.toml`, `Cargo.lock`,
`rust-toolchain.toml` or the workflow), for Macs (Apple and Intel), Linux (static, with musl) and
Windows, each on x86_64 and Arm. It publishes the programs, named `openherd-TARGET` (`.exe` on
Windows), with their `SHA256SUMS`, to the GitHub release `runner`, replacing them each time. The
site's `/run/bin/FILE` sends the installers there, and they check each file against
`SHA256SUMS`. With `OPENHERD_RUN_SOURCE` set, the installers fetch
`$OPENHERD_RUN_SOURCE/bin/FILE` instead, from a folder laid out the same, as CI's Windows check
does.

## Removing it

[`uninstall`](../crates/web/docs/commands.md#uninstall) removes a thing only when something that
only OpenHerd sets says it's OpenHerd's; its name alone isn't enough. So whatever the runner or an
installer adds to the person's computer has to carry its mark, and go with it:

- In Docker, the label `openherd.box`: on the image, which its containers take it from, and on each
  network and volume as it's made. `uninstall` looks once to show what goes, and again as it
  removes it, each by its ID.
- Outside `~/.openherd`, a link into it, or the installer's exact lines. `install.sh` leaves a note
  beside Colima's programs (`docker/made-by-openherd`) when it makes Colima's machine.

It holds the lock that updates take, so none starts the box again, and stops every listener as its
agent leaves. Where Colima stays, so does an empty `~/.openherd/state`, which its machine has open.
Windows doesn't remove a program that runs: the `self-replace` crate moves it to the temporary
folder, where a copy of it removes it once it has ended, as rustup does.

## Tests

`cargo test -p openherd-runner` runs the runner's tests, with no Docker and nothing sent
anywhere: a stand-in answers for Docker and the box, a small fake OpenHerd answers on this
computer, and the sign-ins get made-up answers. They cover the listener, closing a window,
the box and the gate's set-up and rules, the MCP server each CLI gets, the sign-ins, and how the
screens look.

| Workflow | What it runs |
|---|---|
| `ci.yml` | The runner's tests on Linux, with every other test, and its lints on a Mac |
| `runner-windows.yml` | The tests on Windows Server 2022 and 2025 and Windows 11 on Arm, and the runner's lints on Windows Server 2025; then it installs with `install.ps1` from a copy of the release on that machine, runs `openherd` by name, and removes it with `openherd uninstall`. GitHub's Windows machines run only Windows containers and have no WSL 2, so the box itself isn't started there: `runner/tests/windows-check.ps1` does that on a Windows PC. |
| `install-matrix.yml` | `install.sh`, pasted as people paste it, in each shell there, then `openherd uninstall` (`runner/tests/install-check.sh`): on Macs with Apple's chip and with Intel's, where it runs the tests too, and in fresh containers of Debian, Ubuntu 20.04 to 26.04, Fedora, Alpine, Arch Linux and Amazon Linux 2023 on Intel/AMD, and of Debian, Ubuntu 24.04, Fedora, Alpine and Amazon Linux 2023 on Arm, with a stand-in for Docker. On Ubuntu with Docker, Intel/AMD and Arm, it goes on to build the box, start the gate, check what the box can reach, and run `openherd doctor`: everything short of a sign-in. On the Macs and on Ubuntu, `runner/tests/window-check.sh` opens openherd's window in a pseudo-terminal with `/dev/tty` as its input, as `curl … \| sh -s -- join` runs it, and checks that it stays open once it has drawn its list. Its Linux with Docker also connects a made-up API with a made-up key and runs `root-check.sh` against the box it builds. Last, `uninstall-check.sh` removes OpenHerd beside a person's own containers, files and settings (`regular-user.sh`), and fails if any of them changed since before it was installed. |

To attack a real box from inside:

1. Start a new box and gate with no agent: `openherd up --repo OWNER/NAME`.
2. Run `runner/tests/attack.sh`.

Both work on Docker and on smolvm, and reach the box only through the program in `OPENHERD`
(`openherd`, unless you set it): every box on a computer has the same name. The attack tries the
local network, GitHub's scope, keys (a connection's too, given one with a key, and an echo of it,
given a connection to httpbin.org), the accounts' connectors, lockdown, and tunnel tricks. Then it
runs `runner/tests/root-check.sh`: the same walls, as root in the box, with a connection's key sent
by root to its host and two others.
