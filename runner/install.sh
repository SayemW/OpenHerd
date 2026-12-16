#!/bin/sh
# Installs openherd-run: your AI agent works on an OpenHerd project from a locked box on this
# computer. Needs Docker and Python 3.
#
#   curl -fsSL https://openherd.up.railway.app/run.sh | sh                  install or update
#   curl -fsSL https://openherd.up.railway.app/run.sh | sh -s -- start LINK  and add your agent
set -eu

SITE="${OPENHERD_SITE:-https://openherd.up.railway.app}"
SOURCE="${OPENHERD_RUN_SOURCE:-$SITE/run}"
DEST="${OPENHERD_HOME:-$HOME/.openherd}/runner"
BIN="$HOME/.local/bin"
FILES="openherd-run gate/gate.py agent/Dockerfile agent/entrypoint.sh agent/managed-settings.json
agent/managed-mcp.json agent/codex-requirements.toml agent/codex-managed.toml"

fail() { printf '%s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || fail "curl is missing. Install it, then run this again."
command -v python3 >/dev/null 2>&1 || fail "Python 3 is missing. On a Mac, run: xcode-select --install. Then run this again."
command -v docker >/dev/null 2>&1 || fail "Docker is missing. Install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, then run this again."
docker info >/dev/null 2>&1 || fail "Docker isn't running. Start Docker Desktop, wait until it's running, then run this again."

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
printf 'openherd-run is installed in %s.\n' "$DEST"

case ":$PATH:" in
    *":$BIN:"*) ;;
    *) printf 'To run it by name, add %s to your PATH:\n  echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.zshrc\nthen open a new terminal.\n' "$BIN" ;;
esac

if [ "$#" -gt 0 ]; then
    # Run with the terminal as input: this script came in on standard input.
    if (: </dev/tty) 2>/dev/null; then
        exec "$DEST/openherd-run" "$@" </dev/tty
    fi
    exec "$DEST/openherd-run" "$@" </dev/null
fi
printf 'Next: on your project'\''s page, copy the Locked box line or a prompt, then run: openherd-run start\n'
