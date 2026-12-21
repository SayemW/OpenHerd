#!/bin/sh
# Installs the agents' apps named after it (`install-apps claude codex`), at their newest, for every
# agent in the box. The image's build runs it, and so does the runner, in a running box, for an
# agent whose app isn't there yet (`crates/runner/src/sandbox/apps.rs`).
set -e
# The running box's HOME and PATH are the agent's, even for root: files root left there would be in
# its way, and its own Node isn't the one to install with.
export HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
# One at a time: two agents may join with the same new app. An app that's whole has its mark here,
# which the runner looks for.
marks=/opt/apps
mkdir -p "$marks"
exec 9>"$marks/.lock"
flock 9

# Between its tries npm waits up to a minute: with no internet, the person would wait for nothing.
from_npm() { npm install -g --prefix /usr/local --fetch-retry-maxtimeout 10000 "$1"; }

for app in "$@"; do
  [ ! -e "$marks/$app" ] || continue
  case $app in
    claude) from_npm @anthropic-ai/claude-code ;;
    codex) from_npm @openai/codex ;;
    antigravity) # Google's own installer
      curl -fsSL https://antigravity.google/cli/install.sh -o /tmp/antigravity.sh
      bash /tmp/antigravity.sh --dir /usr/local/bin
      rm /tmp/antigravity.sh ;;
    grok) # leaves a second copy of its program in root's home
      from_npm @xai-official/grok
      rm -rf /root/.grok ;;
    copilot) # unpacks its runtime on first run: once here, for the agent (uid 1000), who locks it
      from_npm @github/copilot
      copilot --version
      chown -R 1000:1000 "$COPILOT_CACHE_HOME" ;;
    opencode) from_npm opencode-ai ;;
    *) echo "install-apps: no app called $app" >&2; exit 1 ;;
  esac
  touch "$marks/$app"
done
npm cache clean --force
