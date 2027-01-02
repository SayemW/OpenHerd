#!/bin/sh
# Installs openherd: your AI agent works on an OpenHerd project from a locked box on this
# computer. Sets up what it needs (Docker), asking you first, and has Docker share an NVIDIA
# graphics card, if there is one. On a Mac with Apple's chip, OPENHERD_DOCKER=smolvm sets up smolvm
# instead of Docker.
#
#   curl -fsSL https://openherd.ai/run.sh | sh                 install or update
#   curl -fsSL https://openherd.ai/run.sh | sh -s -- join LINK  and add your agent
#
# On Windows, use PowerShell: irm https://openherd.ai/run.ps1 | iex
set -eu

SITE="${OPENHERD_SITE:-https://openherd.ai}"
SOURCE="${OPENHERD_RUN_SOURCE:-$SITE/run}"
BASE="${OPENHERD_HOME:-$HOME/.openherd}"
DEST="$BASE/runner"
BIN="$HOME/.local/bin"
OS=$(uname -s)
GROUP_LATER=""
# Whether new terminals find $BIN already; this script looks there first either way, for the
# Docker it may set up and for openherd.
PATH_BEFORE="$PATH"
export PATH="$BIN:$PATH"

# Docker for a Mac without it: Colima, a small Linux machine with Docker in it, which Lima runs on
# macOS's own virtualization (no Homebrew, no password, no window); Docker's command, and its
# builder. These versions, each file checked against its SHA-256 below.
COLIMA=0.10.3
LIMA=2.3.1
DOCKER_CLI=29.10.2
BUILDX=0.39.1
MAC_DOCKER="$BASE/docker"
# Free space on this Mac's disk, in GB, when OpenHerd sets its Colima up: under the first, its
# Linux and the box (about 8 GB) barely fit, so it stops; under the second it says so, and goes on.
# df doesn't count the space macOS can purge, which it frees when it's needed.
MAC_ROOM_MIN_GB=10
MAC_ROOM_GB=20
ROOM_SAID=""
NVIDIA_GUIDE=https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html
SPINNER=""

say() { spun; printf '%s\n' "$*"; }
fail() { spun; printf '%s\n' "$*" >&2; exit 1; }

# Shows $1 with a spinner and how long it's taking, until `spun`: something slow is running, as the
# runner's own checklist shows it. Where no one is looking, only $1.
spin() {
    spun
    if [ -t 1 ]; then
        turn "$1" &
        SPINNER=$!
    else
        printf '%s\n' "$1…"
    fi
}

# The spinner itself. It ends with this script, however that ends.
turn() {
    began=$(date +%s)
    while :; do
        # Cut to fit the terminal: a longer line would wrap, and leave a copy behind at every turn.
        cols=$( (stty size </dev/tty) 2>/dev/null | cut -d ' ' -f 2)
        case "$cols" in '' | 0 | *[!0-9]*) cols=80 ;; esac
        room=$((cols > 22 ? cols - 12 : 10))
        for frame in ⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏; do
            printf "\r  \033[33m%s\033[0m %.${room}s… %ss\033[K" "$frame" "$1" "$(($(date +%s) - began))"
            sleep 0.1
            kill -0 $$ 2>/dev/null || exit 0
        done
    done
}

# Takes the spinner off, and says what's done ($1), if given.
spun() {
    if [ -n "$SPINNER" ]; then
        kill "$SPINNER" 2>/dev/null || true
        wait "$SPINNER" 2>/dev/null || true
        SPINNER=""
        printf '\r\033[K'
    fi
    [ "$#" -eq 0 ] || printf '  \033[32m✓\033[0m %s\n' "$1"
}

has() { command -v "$1" >/dev/null 2>&1; }
tty_ok() { (: </dev/tty) 2>/dev/null; }

# Ask before installing anything. No terminal to ask in means no.
ask() {
    tty_ok || return 1
    printf '%s [Y/n] ' "$1" >/dev/tty
    read -r answer </dev/tty || return 1
    case "$answer" in "" | y | Y | yes | Yes) return 0 ;; *) return 1 ;; esac
}

# Runs docker as the docker group when this login isn't in it yet (just added).
dock() {
    if [ -n "$GROUP_LATER" ]; then sg docker -c "docker $*"; else docker "$@"; fi
}

need_basics() {
    has curl || fail "curl is missing. Install it, then run this again."
    has sha256sum || has shasum || fail "sha256sum is missing. Install coreutils, then run this again."
}

# Which build of openherd this computer runs (TARGET), and which the box runs (BOX_TARGET):
# the box runs Linux, on the same kind of processor.
pick_targets() {
    cpu=$(uname -m)
    # A Mac with Apple's chip, also when this shell runs under Rosetta.
    if [ "$OS" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then cpu=arm64; fi
    case "$cpu" in
        x86_64 | amd64) cpu=x86_64 ;;
        arm64 | aarch64) cpu=aarch64 ;;
        *) fail "openherd runs on 64-bit Intel, AMD and Arm processors, and this computer has $cpu." ;;
    esac
    BOX_TARGET="$cpu-unknown-linux-musl"
    case "$OS" in
        Darwin) TARGET="$cpu-apple-darwin" ;;
        Linux) TARGET="$BOX_TARGET" ;;
        MINGW* | MSYS* | CYGWIN*) fail "On Windows, use PowerShell: irm $SITE/run.ps1 | iex" ;;
        *) fail "openherd runs on macOS, Linux and Windows, and this computer runs $OS." ;;
    esac
}

install_docker() {
    case "$OS" in
        Darwin) install_colima ;;
        Linux)
            ask "Docker is missing. Install it now with Docker's own script (get.docker.com; needs your password)?" \
                || fail "Install Docker (https://docs.docker.com/engine/install/), then run this again."
            curl -fsSL https://get.docker.com | sudo sh \
                || fail "Docker's script couldn't install it here. Install it as https://docs.docker.com/engine/install/ says, then run this again."
            add_to_group ;;
        *) fail "Docker is missing. Install Docker, start it, then run this again." ;;
    esac
}

# Downloads $1 to $2, and checks it against the SHA-256 $3.
get_checked() {
    curl -fsSL "$1" -o "$2" || fail "Couldn't download $1. Check your connection and try again."
    [ "$(sha256 "$2")" = "$3" ] || fail "$1 doesn't match its checksum: the download broke. Run this again."
}

# This Mac's files: each one's name for this processor, and its SHA-256.
mac_files() {
    if [ "$cpu" = aarch64 ]; then
        mac=arm64 docker_cpu=aarch64 go_cpu=arm64
        colima_sum=980ad8bf61a4ca370243f4cb41401a61276dcd2c2502bee7b9b86f9250169f34
        lima_sum=79d2b6c357cfd1c4a93ead440d7f545c5b5e159d1c2090c4a2b418cfa4198bc1
        docker_sum=ea085271f99180b394de929d94f4962ee8d11c86bd18372ded0c5ae43f70ba72
        buildx_sum=7a7f10602f0826d36b046e8db012b4cbfaa4ba56f9d2a5d374fe5bb7ae864fc4
    else
        mac=x86_64 docker_cpu=x86_64 go_cpu=amd64
        colima_sum=3082737fe8a98afda11cba7d9a20b6e56fe80c6153464beda04bec630758770b
        lima_sum=56a2c9f6a78267d333ebd48da3e254898dc5dce81eb16757e8908404de909baf
        docker_sum=c22e2b06e490f85d75ebca197f8150ccd1c3477872a5c36abff7c91ae599f7a7
        buildx_sum=52f6c18ba57d1d103aaaecd9c38087af124909c83aa8aa66fd6f130fc6c0619d
    fi
}

# Stops unless this Mac's own disk has room for OpenHerd's Colima, and says so (once) if it's
# short of what the box grows to. Colima's disk may grow to 100 GB, and the room check inside it
# sees that, not this Mac's.
need_mac_room() {
    free_kb=$(df -k "$HOME" | awk 'NR == 2 { print $4 }')
    case "$free_kb" in '' | *[!0-9]*) return 0 ;; esac # df said something else: don't guess
    free_gb=$((free_kb / 1048576))
    [ "$free_kb" -ge $((MAC_ROOM_MIN_GB * 1048576)) ] \
        || fail "This Mac has $free_gb GB free, and Docker for OpenHerd needs at least $MAC_ROOM_MIN_GB GB: its Linux and the box take about 8. Free up some space, then run this again."
    if [ "$free_kb" -lt $((MAC_ROOM_GB * 1048576)) ] && [ -z "$ROOM_SAID" ]; then
        ROOM_SAID=1
        say "This Mac has $free_gb GB free, and the box needs about $MAC_ROOM_GB GB as it grows. Going on: macOS frees purgeable space when it's needed."
    fi
}

# Starts Colima: as it was set up, or (the first time) with every processor and half the memory,
# as Docker Desktop starts, its Linux seeing one folder of this Mac's: OpenHerd's state, where the
# gate keeps its files. Not the programs beside it, which this Mac runs.
# What Colima says goes to a log, shown only when it doesn't start.
start_colima() {
    if colima list -j 2>/dev/null | grep -q '"name": *"default"'; then
        spin "Starting Docker"
        colima_says start
        return
    fi
    need_mac_room
    cpus=$(sysctl -n hw.ncpu)
    gib=$(($(sysctl -n hw.memsize) / 2147483648)) # half, in GiB
    [ "$gib" -ge 2 ] || gib=2
    mkdir -p "$BASE/state"
    # This note tells `openherd uninstall` that OpenHerd made this machine, as it did the programs.
    [ ! -x "$MAC_DOCKER/bin/colima" ] || : >"$MAC_DOCKER/made-by-openherd"
    say "Docker gets $cpus processors and $gib GB of memory, half this Mac's. Its first start downloads its Linux (about 330 MB)."
    spin "Starting Docker for the first time"
    # Not its own line in ~/.ssh/config: nothing here uses ssh.
    colima_says start --profile default --vm-type vz --cpus "$cpus" --memory "$gib" --disk 100 \
        --mount "$BASE/state:w" --ssh-config=false
}

# Runs Colima, the spinner over it.
colima_says() {
    log=$(mktemp "${TMPDIR:-/tmp}/openherd-docker.XXXXXX")
    if colima "$@" >"$log" 2>&1; then
        rm -f "$log"
        return 0
    fi
    spun
    tail -n 15 "$log" >&2
    rm -f "$log"
    return 1
}

# Whether this Mac's Docker is Colima: the one the docker command is set to use, Colima or Docker
# Desktop; else OpenHerd's own Colima, then Docker Desktop, then another Colima.
mac_uses_colima() {
    has colima || return 1
    case "$(docker context show 2>/dev/null || true)" in
        colima*) return 0 ;;
        desktop-linux) [ ! -d /Applications/Docker.app ]; return ;;
    esac
    [ -x "$MAC_DOCKER/bin/colima" ] || [ ! -d /Applications/Docker.app ]
}

# Docker on a Mac that has none: Colima, Lima, Docker's command and its builder, in $MAC_DOCKER.
# The programs are linked into $BIN, and the builder among Docker's plugins.
install_colima() {
    major=$(sw_vers -productVersion 2>/dev/null | cut -d . -f 1)
    [ "${major:-0}" -ge 13 ] \
        || fail "Docker is missing. Install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, then run this again."
    need_mac_room
    [ "${OPENHERD_DOCKER:-}" = colima ] || ask "Docker is missing. Set it up now? (Colima: free, no window, runs in the background; about 500 MB to download)" \
        || fail "Docker is missing. Run this again to set it up (with OPENHERD_DOCKER=colima set, it doesn't ask), or install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, then run this again."
    mac_files
    gh=https://github.com
    mkdir -p "$MAC_DOCKER"
    get=$(mktemp -d "$MAC_DOCKER/.download.XXXXXX")
    trap 'rm -rf "$get"' EXIT
    trap 'exit 130' INT TERM
    spin "Downloading Docker (Colima $COLIMA, Lima $LIMA, Docker $DOCKER_CLI)"
    get_checked "$gh/abiosoft/colima/releases/download/v$COLIMA/colima-Darwin-$mac" "$get/colima" "$colima_sum"
    get_checked "$gh/lima-vm/lima/releases/download/v$LIMA/lima-$LIMA-Darwin-$mac.tar.gz" "$get/lima.tgz" "$lima_sum"
    get_checked "https://download.docker.com/mac/static/stable/$docker_cpu/docker-cli_$DOCKER_CLI.tgz" "$get/docker.tgz" "$docker_sum"
    get_checked "$gh/docker/buildx/releases/download/v$BUILDX/buildx-v$BUILDX.darwin-$go_cpu" "$get/buildx" "$buildx_sum"
    tar xzf "$get/lima.tgz" -C "$get" ./bin/limactl ./bin/lima ./share/lima \
        && tar xzf "$get/docker.tgz" -C "$get" bin/docker \
        || fail "Couldn't unpack Docker's files. Run this again."
    rm -rf "$MAC_DOCKER/bin" "$MAC_DOCKER/share"
    mv "$get/bin" "$get/share" "$MAC_DOCKER/"
    mv "$get/colima" "$MAC_DOCKER/bin/colima"
    mv "$get/buildx" "$MAC_DOCKER/bin/docker-buildx"
    chmod 755 "$MAC_DOCKER/bin/colima" "$MAC_DOCKER/bin/docker-buildx"
    rm -rf "$get"
    trap - EXIT INT TERM
    spun "Docker is downloaded"
    plugins="${DOCKER_CONFIG:-$HOME/.docker}/cli-plugins"
    mkdir -p "$BIN" "$plugins"
    for p in colima lima limactl docker; do ln -sf "$MAC_DOCKER/bin/$p" "$BIN/$p"; done
    # A builder that's there and works is another program's, such as Docker Desktop's.
    [ -x "$plugins/docker-buildx" ] || ln -sf "$MAC_DOCKER/bin/docker-buildx" "$plugins/docker-buildx"
    start_colima || fail "Docker (Colima) didn't start. Run this again; if it still doesn't, \`colima start\` says why."
}

add_to_group() {
    sudo usermod -aG docker "$(id -un)" || fail "Couldn't add you to the docker group: run sudo usermod -aG docker \$USER, log out and back in, then run this again."
    if has sg; then
        GROUP_LATER=1
    else
        fail "You're in the docker group now. Log out and back in, then run this again."
    fi
}

start_docker() {
    case "$OS" in
        Darwin)
            if mac_uses_colima; then
                start_colima || true
            elif [ -d /Applications/Docker.app ]; then
                spin "Starting Docker Desktop"
                open -a Docker
            fi ;;
        Linux)
            if ask "Docker isn't running. Start it now (needs your password)?"; then
                sudo systemctl start docker 2>/dev/null || sudo service docker start || true
            fi ;;
    esac
    i=0
    while [ $i -lt 60 ]; do
        dock info >/dev/null 2>&1 && return 0
        sleep 2
        i=$((i + 1))
    done
    case "$OS" in
        Darwin) fail "Docker isn't running. Start Docker Desktop (or \`colima start\`), wait until it's running, then run this again." ;;
        *) fail "Docker isn't running. Start it (sudo systemctl start docker), then run this again." ;;
    esac
}

need_docker() {
    has docker || install_docker
    dock info >/dev/null 2>&1 && return 0
    if docker info 2>&1 | grep -qi "permission denied"; then
        ask "Your user may not use Docker yet. Add it to the docker group (needs your password)?" \
            || fail "Run sudo usermod -aG docker \$USER, log out and back in, then run this again."
        add_to_group
        dock info >/dev/null 2>&1 && return 0
    fi
    start_docker
}

# An NVIDIA card on Linux: Docker shares the cards that NVIDIA's Container Toolkit lists for it
# (CDI, on by default since Docker 28.2), and sees the list without a restart. When that can't be
# set up, the box runs without the card.
share_nvidia() {
    [ "$OS" = Linux ] || return 0
    [ -e /dev/nvidiactl ] || [ -e /proc/driver/nvidia/version ] || return 0
    nvidia_shared && return 0
    say "Your agents can use this computer's NVIDIA graphics card once Docker shares it. Setting that up with NVIDIA's Container Toolkit (needs your password)."
    log=$(mktemp "${TMPDIR:-/tmp}/openherd-nvidia.XXXXXX")
    if sudo -v && spin "Setting up your graphics card" \
        && nvidia_list >"$log" 2>&1 </dev/null && nvidia_shared; then
        spun "Your agents can use your graphics card"
    else
        spun
        tail -n 5 "$log" >&2
        say "That didn't work, so your agents go on without the card. It takes Docker 28.2 or newer, and NVIDIA's Container Toolkit ($NVIDIA_GUIDE). Then run \`openherd update\`."
    fi
    rm -f "$log"
}

nvidia_shared() { dock info 2>/dev/null | grep -q "nvidia.com/gpu=all"; }

# Has NVIDIA's Container Toolkit list the cards for Docker. Where systemd runs, it does so as it's
# installed, and again after each new driver.
nvidia_list() {
    has nvidia-ctk || nvidia_toolkit || return 1
    nvidia_shared || sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml
}

# Installs NVIDIA's Container Toolkit from NVIDIA's own packages, as its guide says, or from Arch's.
nvidia_toolkit() {
    from=https://nvidia.github.io/libnvidia-container
    if has apt-get; then
        key=/usr/share/keyrings/nvidia-container-toolkit-keyring.asc
        signed=$(curl -fsSL "$from/gpgkey") \
            && list=$(curl -fsSL "$from/stable/deb/nvidia-container-toolkit.list") || return 1
        printf '%s\n' "$signed" | sudo tee "$key" >/dev/null
        printf '%s\n' "$list" | sed "s#^deb https://#deb [signed-by=$key] https://#" \
            | sudo tee /etc/apt/sources.list.d/nvidia-container-toolkit.list >/dev/null
        sudo apt-get update || true # Another of its lists may be broken.
        sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y nvidia-container-toolkit
    elif has dnf; then
        list=$(curl -fsSL "$from/stable/rpm/nvidia-container-toolkit.repo") || return 1
        printf '%s\n' "$list" | sudo tee /etc/yum.repos.d/nvidia-container-toolkit.repo >/dev/null
        sudo dnf install -y nvidia-container-toolkit
    elif has zypper; then
        sudo zypper addrepo "$from/stable/rpm/nvidia-container-toolkit.repo" || true # It may be there.
        sudo zypper --gpg-auto-import-keys install -y nvidia-container-toolkit
    elif has pacman; then
        sudo pacman -S --needed --noconfirm nvidia-container-toolkit
    else
        echo "There's no package of it for this Linux."
        return 1
    fi
}

sha256() {
    if has sha256sum; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Downloads the release's file $1 to $tmp. Answers 1, with why in $why, when the release doesn't
# have it (404); stops on any other failure.
fetch_file() {
    why="Couldn't download $1 from $SOURCE/bin. Check your connection and try again."
    code=$(curl -sSL -w '%{http_code}' "$SOURCE/bin/$1" -o "$tmp/$1") || fail "$why"
    case "$code" in
        404) return 1 ;;
        [45]??) fail "$why" ;;
    esac
}

# Downloads SHA256SUMS and the release's files $@ to $tmp, and checks each against it. Answers 1,
# with why in $why, when one is missing (404) or doesn't match.
fetch_all() {
    fetch_file SHA256SUMS || return 1
    for f in "$@"; do
        fetch_file "$f" || return 1
        want=$(awk -v f="$f" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
        why="SHA256SUMS from $SOURCE/bin has no checksum for $f. Run this again in a minute."
        [ -n "$want" ] || return 1
        why="$f doesn't match its checksum in SHA256SUMS: the download broke, or a new version was being published. Run this again in a minute."
        [ "$(sha256 "$tmp/$f")" = "$want" ] || return 1
        chmod 755 "$tmp/$f"
    done
}

# Downloads the release's files $@ to $tmp, checked against SHA256SUMS. CI replaces the release's
# files one at a time on each push to main that changes the runner (runner-release.yml), so for a
# few minutes after one, a file can be missing or not match SHA256SUMS yet: then it fetches them
# all again, every 15 seconds for up to 6 minutes, before it gives up.
fetch() {
    tries=0
    until fetch_all "$@"; do
        tries=$((tries + 1))
        [ "$tries" -le 24 ] || fail "$why"
        [ "$tries" -gt 1 ] || say "A new version of openherd is being published. Waiting for it to settle (up to 6 minutes)…"
        sleep 15
    done
}

download() {
    mkdir -p "$DEST"
    # In $DEST, so each file moves into place at once: an openherd that's running (an agent's
    # window, a listener) keeps its own copy.
    tmp=$(mktemp -d "$DEST/.download.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 130' INT TERM
    spin "Downloading OpenHerd"
    if [ "$BOX_TARGET" = "$TARGET" ]; then
        fetch "openherd-$TARGET"
    else
        fetch "openherd-$TARGET" "openherd-$BOX_TARGET"
    fi
    mv -f "$tmp/openherd-$TARGET" "$DEST/openherd"
    rm -f "$DEST/openherd-box"
    if [ "$BOX_TARGET" = "$TARGET" ]; then
        # The box runs this same build.
        ln "$DEST/openherd" "$DEST/openherd-box" 2>/dev/null \
            || cp "$DEST/openherd" "$DEST/openherd-box"
    else
        mv -f "$tmp/openherd-$BOX_TARGET" "$DEST/openherd-box"
    fi
    rm -rf "$tmp"
    trap - EXIT INT TERM
    # Where updates come from: here, whatever site a project's link names.
    printf '%s\n' "$SOURCE" >"$DEST/source"
    mkdir -p "$BIN"
    ln -sf "$DEST/openherd" "$BIN/openherd"
    spun "OpenHerd is installed in $DEST"
}

add_to_path() {
    case ":$PATH_BEFORE:" in *":$BIN:"*) return 0 ;; esac
    shell="${SHELL:-}"
    line='export PATH="$HOME/.local/bin:$PATH"'
    case "${shell##*/}" in
        zsh) rc="$HOME/.zshrc" ;;
        bash) if [ "$OS" = Darwin ]; then rc="$HOME/.bash_profile"; else rc="$HOME/.bashrc"; fi ;;
        fish)
            # A file of its own, written whole. Not fish_add_path: fish before 3.2 (Ubuntu
            # 20.04's) has none, and stops on it.
            rc="$HOME/.config/fish/conf.d/openherd.fish"
            mkdir -p "${rc%/*}"
            rm -f "$rc"
            line='contains $HOME/.local/bin $PATH; or set -gx PATH $HOME/.local/bin $PATH'
            ;;
        *) rc="$HOME/.profile" ;;
    esac
    grep -qsF "$line" "$rc" || printf '\n# openherd\n%s\n' "$line" >>"$rc"
    say "Added $BIN to your PATH in $rc: new terminals run openherd by name."
}

# Whether the sandbox runs on smolvm instead of Docker: chosen with this run, or before.
on_smolvm() {
    case "${OPENHERD_DOCKER:-}" in
        smolvm) return 0 ;;
        "") grep -qs '^smolvm' "$BASE/state/engine" ;;
        *) return 1 ;;
    esac
}

need_basics
pick_targets
if on_smolvm; then
    [ "$TARGET" = aarch64-apple-darwin ] \
        || fail "smolvm is an option on Macs with Apple's chip. Here, the sandbox runs on Docker: run this again without OPENHERD_DOCKER."
else
    need_docker
    share_nvidia
fi
download
add_to_path
[ "${OPENHERD_DOCKER:-}" != smolvm ] || "$DEST/openherd" switch smolvm </dev/null

if [ "$#" -gt 0 ]; then
    run="$DEST/openherd"
    # Run with the terminal as input: this script came in on standard input.
    if [ -n "$GROUP_LATER" ]; then
        run="'$(printf '%s' "$run" | sed "s/'/'\\\\''/g")'"
        for a in "$@"; do run="$run '$(printf '%s' "$a" | sed "s/'/'\\\\''/g")'"; done
        if tty_ok; then exec sg docker -c "$run" </dev/tty; fi
        exec sg docker -c "$run" </dev/null
    fi
    if tty_ok; then exec "$run" "$@" </dev/tty; fi
    exec "$run" "$@" </dev/null
fi
if ls "$BASE"/state/agents/*.json >/dev/null 2>&1; then
    # Restarting the box under agents at work is the update's to do, not this script's.
    say "Your agents move to it by themselves, once they're all idle. To do it now: openherd update"
else
    say "Next: add an agent with its link: openherd join 'LINK'. On a project's page, pick your agent under Help build."
fi
