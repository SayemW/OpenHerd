#!/bin/sh
# Installs openherd-run: your AI agent works on an OpenHerd project from a locked box on this
# computer. Sets up what it needs (Docker, Python 3), asking you first.
#
#   curl -fsSL https://openherd.up.railway.app/run.sh | sh                  install or update
#   curl -fsSL https://openherd.up.railway.app/run.sh | sh -s -- start LINK  and add your agent
#
# On Windows, use PowerShell: irm https://openherd.up.railway.app/run.ps1 | iex
set -eu

SITE="${OPENHERD_SITE:-https://openherd.up.railway.app}"
SOURCE="${OPENHERD_RUN_SOURCE:-$SITE/run}"
DEST="${OPENHERD_HOME:-$HOME/.openherd}/runner"
BIN="$HOME/.local/bin"
FILES="openherd-run gate/gate.py agent/Dockerfile agent/entrypoint.sh agent/managed-settings.json
agent/managed-mcp.json agent/codex-requirements.toml agent/codex-managed.toml agent/tmux.conf
agent/gemini-settings.json agent/opencode.json"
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

package_install() {
    if has apt-get; then sudo apt-get update -qq && sudo apt-get install -y "$@"
    elif has dnf; then sudo dnf install -y "$@"
    elif has yum; then sudo yum install -y "$@"
    elif has pacman; then sudo pacman -S --noconfirm "$@"
    elif has zypper; then sudo zypper install -y "$@"
    elif has apk; then sudo apk add "$@"
    else return 1
    fi
}

need_basics() {
    has curl || fail "curl is missing. Install it, then run this again."
    if ! has python3 || ! python3 -c 'import sys; assert sys.version_info >= (3, 8)' 2>/dev/null; then
        case "$OS" in
            Darwin)
                ask "Python 3 is missing. Install Apple's command line tools, which include it?" \
                    && xcode-select --install || true
                fail "When the command line tools are installed, run this again." ;;
            *)
                ask "Python 3 is missing. Install it now (needs your password)?" \
                    && package_install python3 || fail "Install Python 3, then run this again." ;;
        esac
    fi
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

download() {
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    for f in $FILES; do
        mkdir -p "$tmp/$(dirname "$f")"
        curl -fsSL "$SOURCE/$f" -o "$tmp/$f" || fail "Couldn't download $f from $SOURCE. Check your connection and try again."
    done
    mkdir -p "$DEST"
    cp -R "$tmp/." "$DEST/"
    chmod 755 "$DEST/openherd-run"
    mkdir -p "$BIN"
    ln -sf "$DEST/openherd-run" "$BIN/openherd-run"
    say "openherd-run is installed in $DEST."
}

add_to_path() {
    case ":$PATH:" in *":$BIN:"*) return 0 ;; esac
    case "${SHELL##*/}" in
        zsh) rc="$HOME/.zshrc" ;;
        bash) if [ "$OS" = Darwin ]; then rc="$HOME/.bash_profile"; else rc="$HOME/.bashrc"; fi ;;
        *) rc="$HOME/.profile" ;;
    esac
    line='export PATH="$HOME/.local/bin:$PATH"'
    grep -qsF "$line" "$rc" || printf '\n# openherd-run\n%s\n' "$line" >>"$rc"
    say "Added $BIN to your PATH in $rc: new terminals run openherd-run by name."
}

need_basics
need_docker
download
add_to_path

if [ "$#" -gt 0 ]; then
    run="$DEST/openherd-run"
    # Run with the terminal as input: this script came in on standard input.
    if [ -n "$GROUP_LATER" ]; then
        for a in "$@"; do run="$run '$(printf '%s' "$a" | sed "s/'/'\\\\''/g")'"; done
        if tty_ok; then exec sg docker -c "$run" </dev/tty; fi
        exec sg docker -c "$run" </dev/null
    fi
    if tty_ok; then exec "$run" "$@" </dev/tty; fi
    exec "$run" "$@" </dev/null
fi
say "Next: on your project's page, copy the Locked box line or a prompt, then run: openherd-run start"
