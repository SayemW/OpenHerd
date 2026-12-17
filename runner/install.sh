#!/bin/sh
# Installs openherd: your AI agent works on an OpenHerd project from a locked box on this
# computer. Sets up what it needs (Docker), asking you first.
#
#   curl -fsSL https://openherd.ai/run.sh | sh                 install or update
#   curl -fsSL https://openherd.ai/run.sh | sh -s -- join LINK  and add your agent
#
# On Windows, use PowerShell: irm https://openherd.ai/run.ps1 | iex
set -eu

SITE="${OPENHERD_SITE:-https://openherd.ai}"
SOURCE="${OPENHERD_RUN_SOURCE:-$SITE/run}"
DEST="${OPENHERD_HOME:-$HOME/.openherd}/runner"
BIN="$HOME/.local/bin"
OS=$(uname -s)
GROUP_LATER=""

say() { printf '%s\n' "$*"; }
fail() { printf '%s\n' "$*" >&2; exit 1; }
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
        Darwin)
            if has brew && ask "Docker is missing. Install it now with Homebrew? (Colima: free, no window, runs in the background)"; then
                brew install colima docker || fail "Homebrew couldn't install Docker. Install Docker Desktop instead: https://www.docker.com/products/docker-desktop"
                colima start --cpu 2 --memory 4 || fail "Colima didn't start: run \`colima start\`, then this again."
            else
                fail "Docker is missing. Install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, then run this again."
            fi ;;
        Linux)
            ask "Docker is missing. Install it now with Docker's own script (get.docker.com; needs your password)?" \
                || fail "Install Docker (https://docs.docker.com/engine/install/), then run this again."
            curl -fsSL https://get.docker.com | sudo sh \
                || fail "Docker's script couldn't install it here. Install it as https://docs.docker.com/engine/install/ says, then run this again."
            add_to_group ;;
        *) fail "Docker is missing. Install Docker, start it, then run this again." ;;
    esac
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
            if [ -d /Applications/Docker.app ]; then
                say "Starting Docker Desktop…"
                open -a Docker
            elif has colima; then
                colima start --cpu 2 --memory 4 || true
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

sha256() {
    if has sha256sum; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Downloads the release's file $1 to $tmp, and checks it against SHA256SUMS.
fetch() {
    curl -fsSL "$SOURCE/bin/$1" -o "$tmp/$1" \
        || fail "Couldn't download $1 from $SOURCE/bin. Check your connection and try again."
    [ "$1" = SHA256SUMS ] && return 0
    want=$(awk -v f="$1" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
    [ -n "$want" ] || fail "SHA256SUMS from $SOURCE/bin has no checksum for $1. Run this again in a minute."
    [ "$(sha256 "$tmp/$1")" = "$want" ] \
        || fail "$1 doesn't match its checksum in SHA256SUMS: the download broke, or a new version was being published. Run this again in a minute."
    chmod 755 "$tmp/$1"
}

# The Python runner's files, from before openherd was one binary. Its gate reads its script
# from gate/ while it runs, and drops its rules if the file goes, so gate/ stays until it stops.
remove_python_runner() {
    rm -rf "$DEST/agent" "$DEST/ui.py" "$DEST/__pycache__"
    dock inspect -f '{{.State.Running}}{{.Config.Cmd}}' openherd-gate 2>/dev/null \
        | grep -q '^true.*gate\.py' || rm -rf "$DEST/gate"
}

download() {
    mkdir -p "$DEST"
    # In $DEST, so each file moves into place at once: an openherd that's running (an agent's
    # window, a listener) keeps its own copy.
    tmp=$(mktemp -d "$DEST/.download.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 130' INT TERM
    fetch SHA256SUMS
    fetch "openherd-$TARGET"
    [ "$BOX_TARGET" = "$TARGET" ] || fetch "openherd-$BOX_TARGET"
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
    # The runner's files under its old name, openherd-run.
    rm -f "$DEST/openherd-run" "$DEST/openherd-run-box"
    remove_python_runner
    mkdir -p "$BIN"
    ln -sf "$DEST/openherd" "$BIN/openherd"
    # The old name runs it too, so commands copied before still work.
    ln -sf "$DEST/openherd" "$BIN/openherd-run"
    say "openherd is installed in $DEST."
}

add_to_path() {
    case ":$PATH:" in *":$BIN:"*) return 0 ;; esac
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

need_basics
pick_targets
need_docker
download
add_to_path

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
say "Next: on a project's page, pick your agent under Help build and paste the command it gives."
