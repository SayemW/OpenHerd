#!/bin/bash
# `openherd uninstall` on a Linux computer with Docker, with the box running, agents in it and a
# person's own things beside it (regular-user.sh): what it won't do, then that it takes away
# everything of OpenHerd's and leaves everything else as it was.
#
#   uninstall-check.sh BEFORE
#
# BEFORE is `regular-user.sh list` from before OpenHerd was installed.
set -uo pipefail

before=$1
here=$(dirname "$0")
state=$HOME/.openherd/state
work=$(mktemp -d)
failed=0

# check WHAT COMMAND...: ok when COMMAND succeeds.
check() {
    local what=$1
    shift
    if "$@"; then echo "ok    $what"; else
        echo "FAIL  $what"
        failed=$((failed + 1))
    fi
}
said() { grep -qF -- "$1" "$work/out"; }
# Runs openherd uninstall, shows what it said, and keeps it and its exit code.
uninstall() {
    echo "\$ openherd uninstall $*"
    openherd uninstall "$@" </dev/null >"$work/out" 2>&1
    code=$?
    sed 's/^/      | /' "$work/out"
}
# Whether everything of OpenHerd's is still here: its containers run, and the rest is there.
all_here() {
    [ "$(docker inspect -f '{{.State.Running}}' openherd-box openherd-gate | sort -u)" = true ] \
        && docker network inspect openherd-net openherd-out >/dev/null \
        && docker volume inspect openherd-home openherd-work >/dev/null \
        && docker image inspect openherd-agent:latest >/dev/null \
        && [ -x ~/.openherd/runner/openherd ] && [ -L ~/.local/bin/openherd ] && [ -d "$state/keys" ]
}

echo "== With no terminal to ask in, and OpenHerd's things used by another container"
docker create --name regular-peek --network openherd-out -v openherd-work:/work openherd-agent:latest true >/dev/null
uninstall
check "it fails, and removes nothing" [ "$code" = 1 ]
check "... saying so" said "Nothing was removed: there's no terminal"
for thing in "the network openherd-out" "the volume openherd-work" "the image openherd-agent:latest"; do
    check "$thing would stay, and what uses it is named" said "$thing, used by regular-peek"
done
check "everything is still here" all_here
docker rm regular-peek >/dev/null

echo "== At a terminal: Enter alone is no"
printf '\n' | script -qec "stty cols 200; openherd uninstall" /dev/null >"$work/out" 2>&1
check "it ends well" [ $? = 0 ]
sed 's/^/      | /' "$work/out"
check "it names the agents" said "ci-stayer (ci)"
check "it asks, with no as the default" said "[y/N]"
check "it removes nothing" said "Nothing was removed."
check "everything is still here" all_here

echo "== An agent whose OpenHerd can't be reached"
key=herd_gate_0123456789abcdef0123456789abcdef
echo made-up >"$state/keys/$key"
away='"name": "ci-away", "project": "ci", "agent": "claude"'
echo "{$away, \"site\": \"http://127.0.0.1:9\", \"key\": \"$key\"}" >"$state/agents/ci-away.json"
uninstall --yes
check "it fails" [ "$code" = 1 ]
check "... naming the agent and its project" said "ci-away in ci (127.0.0.1:9)"
check "its key is still here" [ -s "$state/keys/$key" ]
check "everything is still here" all_here

echo "== Docker that doesn't answer"
DOCKER_HOST=unix:///nonexistent uninstall --yes
check "it fails, and removes nothing" [ "$code" = 1 ]
check "... saying so" said "Nothing was removed: the box and your agents' folders are in Docker"
check "everything is still here" all_here

echo "== A folder that isn't OpenHerd's"
OPENHERD_HOME=$HOME uninstall --yes --force
check "it fails, and removes nothing" [ "$code" = 1 ]
check "... saying so" said "may not be OpenHerd's own folder"
check "everything is still here" all_here

echo "== For real, once that agent can leave, and while an update runs"
echo "{$away, \"site\": \"https://registry.npmjs.org\", \"key\": \"$key\"}" >"$state/agents/ci-away.json"
cp ~/.openherd/runner/openherd "$work/openherd"
flock "$state/update.lock" sleep 5 &
sleep 1
uninstall --yes
check "it ends well" [ "$code" = 0 ]
check "it waited for the update" said "OpenHerd's own update runs now"
check "its folder is gone" [ ! -e ~/.openherd ]
check "its link is gone" [ ! -L ~/.local/bin/openherd ]
check "nothing in Docker has its label" [ -z "$(docker ps -aq --filter label=openherd.box
    docker network ls -q --filter label=openherd.box
    docker volume ls -q --filter label=openherd.box
    docker image ls -aq --filter label=openherd.box)" ]

echo "== Again, with nothing to remove"
"$work/openherd" uninstall --yes | tee "$work/out"
check "it ends well" [ "${PIPESTATUS[0]}" = 0 ]
check "... saying so" said "there's nothing to remove"

echo "== What changed on this computer since before OpenHerd was installed"
bash "$here/regular-user.sh" list >"$work/after.txt"
diff "$before" "$work/after.txt" >"$work/changed"
sed 's/^/      | /' "$work/changed"
# The installer's lines for ~/.local/bin, which the person's own program there needs: they stay.
printf '\n# openherd\nexport PATH="$HOME/.local/bin:$PATH"\n' >"$work/lines"
check "nothing but ~/.bashrc, which keeps the PATH lines" \
    [ "$(grep '^[<>]' "$work/changed" | grep -vF '  ./dotfiles/bashrc')" = "$(sed 's/^/> /' "$work/lines")" ]

rm -rf "$work"
echo "$failed failed"
[ "$failed" = 0 ]
