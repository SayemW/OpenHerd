# The OpenHerd agent box: Claude Code and Codex, run by a user who can't change the lockdown.
FROM node:22-bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git jq python3 procps util-linux dnsutils less \
 && install -d -m 0755 /etc/apt/keyrings \
 && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /etc/apt/keyrings/githubcli.gpg \
 && echo "deb [signed-by=/etc/apt/keyrings/githubcli.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list \
 && apt-get update && apt-get install -y --no-install-recommends gh \
 && rm -rf /var/lib/apt/lists/*

RUN npm install -g @anthropic-ai/claude-code @openai/codex && npm cache clean --force

# Admin lockdown: root-owned, read-only for the agent.
COPY managed-settings.json managed-mcp.json /etc/claude-code/
COPY codex-requirements.toml /etc/codex/requirements.toml
COPY codex-managed.toml /etc/codex/managed_config.toml
RUN chmod 0644 /etc/claude-code/* /etc/codex/* && chmod 0755 /etc/claude-code /etc/codex

# The agent: no sudo, no password, home holds only what we put there.
RUN userdel -r node 2>/dev/null; useradd -m -u 1000 -s /bin/bash agent \
 && install -d -o agent -g agent /home/agent/openherd
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod 0755 /usr/local/bin/entrypoint.sh
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["sleep", "infinity"]
