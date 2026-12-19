#!/bin/sh
# Readies a fresh Linux container for install-check.sh, as root. With no curl, the installer must
# say it's missing (people paste `curl … | sh`, so they have it); then curl goes in, and the
# shells people use, where the distribution has them. Nothing else the installer needs is added:
# if it's missing, install-check.sh shows it.
set -u
grep PRETTY_NAME /etc/os-release 2>/dev/null

if command -v apt-get >/dev/null 2>&1; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    add() { apt-get install -y -qq --no-install-recommends "$@" >/dev/null; }
elif command -v apk >/dev/null 2>&1; then
    add() { apk add -q "$@"; }
elif command -v dnf >/dev/null 2>&1; then
    # dnf keeps to a mirror that sends 1 kB a second, which held this up until CI's time was over.
    # Below 200 kB a second for 10 seconds, it takes the next one.
    add() { dnf install -y -q --setopt=minrate=200k --setopt=timeout=10 "$@" >/dev/null; }
elif command -v pacman >/dev/null 2>&1; then
    pacman -Syu --noconfirm >/dev/null
    add() { pacman -S --noconfirm --needed "$@" >/dev/null; }
else
    echo "FAIL  no package manager this knows"
    exit 1
fi

if ! command -v curl >/dev/null 2>&1; then
    out=$(sh "$(dirname "$0")/../install.sh" 2>&1)
    status=$?
    printf '%s\n' "$out" | sed 's/^/      | /'
    if [ "$status" = 1 ] && printf '%s' "$out" | grep -q curl; then
        echo "ok    with no curl, the installer says it's missing"
    else
        echo "FAIL  with no curl, the installer says it's missing"
        exit 1
    fi
    add curl || exit 1
fi
for shell in bash zsh fish; do
    command -v "$shell" >/dev/null 2>&1 || add "$shell" 2>/dev/null || echo "skip  $shell: not in this distribution"
done

