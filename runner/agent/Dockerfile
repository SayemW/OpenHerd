# The OpenHerd agent box: a fresh sandbox with the agent CLIs, for a user without root. The
# person's accounts and keys stay outside, at the gate, which runs from this image too, in a
# container of its own.
FROM node:22-bookworm-slim

# python3 is for the agents' own work.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git jq python3 procps util-linux dnsutils less tmux \
 && install -d -m 0755 /etc/apt/keyrings \
 && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /etc/apt/keyrings/githubcli.gpg \
 && echo "deb [signed-by=/etc/apt/keyrings/githubcli.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list \
 && apt-get update && apt-get install -y --no-install-recommends gh \
 && rm -rf /var/lib/apt/lists/*

# `openherd update` changes FRESH to fetch the newest versions.
ARG FRESH=0
RUN : "$FRESH" && npm install -g @anthropic-ai/claude-code @openai/codex @github/copilot \
      @xai-official/grok opencode-ai \
 && npm cache clean --force
# Antigravity CLI comes from Google's own installer.
RUN : "$FRESH" && curl -fsSL https://antigravity.google/cli/install.sh | bash -s -- --dir /usr/local/bin
# Copilot unpacks its runtime on first run: once here, for every agent, which reads it and can't
# change it.
ENV COPILOT_CACHE_HOME=/opt/copilot
RUN copilot --version

# Defaults the agent may change in its own config.
COPY grok-managed.toml /etc/grok/managed_config.toml
COPY opencode.json /etc/opencode/opencode.json
COPY tmux.conf /etc/tmux.conf
RUN chmod 0644 /etc/grok/* /etc/opencode/* /etc/tmux.conf && chmod 0755 /etc/grok /etc/opencode

# The agents: no sudo, no password. Each runs as a user of its own, with its own home in
# openherd/.homes and its own folder in openherd (the runner adds them); none can list the others.
# `agent` is the box's own user, the one agents shared before.
RUN userdel -r node 2>/dev/null; useradd -m -u 1000 -s /bin/bash agent \
 && chmod 0711 /home/agent && install -d -m 0711 /home/agent/openherd /home/agent/openherd/.homes
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod 0755 /usr/local/bin/entrypoint.sh

# openherd, for Linux: the box's helpers (`openherd box …`), which the agent can run but
# not change, and the gate (`openherd gate`). Last, so a new runner rebuilds only this.
COPY openherd /usr/local/bin/openherd
RUN chmod 0755 /usr/local/bin/openherd
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["sleep", "infinity"]
