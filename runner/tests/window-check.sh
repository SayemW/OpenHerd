#!/bin/sh
# openherd's window stays open with /dev/tty as its input, as `curl … | sh -s -- join LINK` runs
# it: the installer came in on standard input, so it hands openherd the terminal. Here in a
# pseudo-terminal, with an agent that left lately, so `openherd` alone shows its list of agents
# and waits for a key. Once it has drawn the list, it must still be waiting 3 seconds on.
#
#   window-check.sh OPENHERD
set -u

openherd=$1
dir=$(mktemp -d)
export OPENHERD_HOME="$dir/openherd" TERM=xterm-256color
mkdir -p "$OPENHERD_HOME/state/agents/left"
printf '{"name":"window-check","agent":"claude","project":"window-check","site":"https://openherd.invalid"}\n' \
    >"$OPENHERD_HOME/state/agents/left/window-check.json"

# In the pseudo-terminal: a size, then openherd in the shell's place, its pid written down.
run="echo \$\$ >'$dir/pid'; stty rows 30 cols 100; exec '$openherd' </dev/tty"
# The pseudo-terminal's own input (a pipe from sleep) stays open meanwhile; sleep holds none of
# this script's output, so whatever reads it isn't kept waiting.
if [ "$(uname -s)" = Darwin ]; then
    sleep 60 2>/dev/null | script -q /dev/null sh -c "$run" >"$dir/screen" 2>&1 &
else
    sleep 60 2>/dev/null | script -qec "$run" /dev/null >"$dir/screen" 2>&1 &
fi
# A program built moments ago may take a while to start the first time (macOS checks it).
i=0
until grep -q '@window-check' "$dir/screen" 2>/dev/null || [ "$i" -ge 60 ]; do
    i=$((i + 1))
    sleep 1
done
sleep 3

failed=0
pid=$(cat "$dir/pid" 2>/dev/null)
if grep -q '@window-check' "$dir/screen" 2>/dev/null; then
    echo "ok    it drew its list of agents"
else
    echo "FAIL  it drew no list of agents"
    failed=1
fi
# Open: openherd still running, and still in its window (the screen it switched to, which it
# leaves on closing, before it may go on to other work).
if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && ! grep -q "$(printf '\033')\[?1049l" "$dir/screen"; then
    echo "ok    the window is still open 3 seconds on, waiting for a key"
else
    echo "FAIL  the window closed at once"
    failed=1
fi
if [ "$failed" = 1 ]; then
    echo "What it showed:"
    tail -c 2000 "$dir/screen" | cat -v
    echo
fi
# On a Mac, whether kqueue can watch /dev/tty here: where it can't, a window that waits for keys
# with it (crossterm without its use-dev-tty feature) closes at once, and this check catches that.
if [ "$(uname -s)" = Darwin ] && command -v python3 >/dev/null 2>&1; then
    probe='import os, select
fd = os.open("/dev/tty", os.O_RDWR)
got = select.kqueue().control([select.kevent(fd, select.KQ_FILTER_READ, select.KQ_EV_ADD)], 1, 0)
print("note  kqueue can watch /dev/tty on this Mac:", "no" if got and got[0].flags & select.KQ_EV_ERROR else "yes")'
    sleep 3 | script -q /dev/null python3 -I -c "$probe" | tr -d '\r'
fi
[ -z "$pid" ] || kill "$pid" 2>/dev/null
sleep 1
rm -rf "$dir"
exit "$failed"
