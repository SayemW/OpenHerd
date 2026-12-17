#!/bin/sh
# openherd's window stays open with /dev/tty as its input, as `curl … | sh -s -- join LINK` runs
# it: the installer came in on standard input, so it hands openherd the terminal. Here in a
# pseudo-terminal, with an agent that left lately, so `openherd` alone shows its list of agents
# and waits for a key. It must still be waiting after 5 seconds, and have drawn something.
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
# The pseudo-terminal's own input (a pipe from sleep) stays open meanwhile.
if [ "$(uname -s)" = Darwin ]; then
    sleep 60 | script -q /dev/null sh -c "$run" >"$dir/screen" 2>&1 &
else
    sleep 60 | script -qec "$run" /dev/null >"$dir/screen" 2>&1 &
fi
sleep 5

failed=0
pid=$(cat "$dir/pid" 2>/dev/null)
if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    echo "ok    the window is still open after 5 seconds, waiting for a key"
else
    echo "FAIL  the window closed at once"
    failed=1
fi
if [ -s "$dir/screen" ]; then
    echo "ok    it drew its list"
else
    echo "FAIL  it drew nothing"
    failed=1
fi
[ -z "$pid" ] || kill "$pid" 2>/dev/null
sleep 1
rm -rf "$dir"
exit "$failed"
