# The OpenHerd agent box: a fresh sandbox with the agent CLIs, a browser and build tools, where
# the agents are admin (sudo) and nothing leaves but through the gate. The person's accounts and
# keys stay outside, at the gate, which runs from this image too, in a container of its own.
FROM node:24-bookworm-slim
# OpenHerd's: `openherd update` removes what older builds of the box leave, by this label.
LABEL openherd.box="1"

# Tools for the agents' own work: Python with venv and pip, a C toolchain, unzip; sudo; and NSS's
# certutil, which puts the gate's certificate in the browser's store as the box starts; tzdata, for
# the person's time zone (TZ).
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git jq python3 python3-pip python3-venv build-essential unzip \
      procps util-linux dnsutils less tmux sudo libnss3-tools tzdata \
 && install -d -m 0755 /etc/apt/keyrings \
 && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /etc/apt/keyrings/githubcli.gpg \
 && echo "deb [signed-by=/etc/apt/keyrings/githubcli.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list \
 && apt-get update && apt-get install -y --no-install-recommends gh \
 && rm -rf /var/lib/apt/lists/*

# A browser the agents drive: Playwright's Chromium and the libraries it needs, in a folder every
# agent shares and may add other versions to. Chromium goes through the gate as everything does
# (HTTPS_PROXY), and trusts it by the agent's NSS store, which the entrypoint fills.
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/playwright
RUN npm install -g playwright && playwright install --with-deps chromium \
 && chown -R 1000:1000 /opt/playwright && npm cache clean --force && rm -rf /var/lib/apt/lists/*

# `openherd update` changes FRESH to fetch the newest versions.
ARG FRESH=0
RUN : "$FRESH" && npm install -g @anthropic-ai/claude-code @openai/codex @github/copilot \
      @xai-official/grok opencode-ai \
 && npm cache clean --force
# Antigravity CLI comes from Google's own installer.
RUN : "$FRESH" && curl -fsSL https://antigravity.google/cli/install.sh | bash -s -- --dir /usr/local/bin
# Copilot unpacks its runtime on first run: once here, for the agent (uid 1000), who keeps its
# locks there too.
ENV COPILOT_CACHE_HOME=/opt/copilot
RUN copilot --version && chown -R 1000:1000 /opt/copilot

# Defaults the agent may change in its own config.
COPY grok-managed.toml /etc/grok/managed_config.toml
COPY opencode.json /etc/opencode/opencode.json
COPY tmux.conf /etc/tmux.conf
RUN chmod 0644 /etc/grok/* /etc/opencode/* /etc/tmux.conf && chmod 0755 /etc/grok /etc/opencode
# Git reaches GitHub over HTTPS, through the gate: the box has no SSH and no route for it. Links
# written for SSH, as submodules' often are, go over HTTPS instead.
RUN git config --system url."https://github.com/".insteadOf "git@github.com:" \
 && git config --system --add url."https://github.com/".insteadOf "ssh://git@github.com/"
# Plain `pip install` works, as the agent (into ~/.local) and under sudo: the box is the agents'
# to change, so Debian's rule that keeps pip off the system's Python (PEP 668) is off.
RUN printf '[global]\nbreak-system-packages = true\n' > /etc/pip.conf

# The agent: admin in the box with sudo, no password; its home holds only what we put there.
# Commands under sudo keep the box's way out, the gate as their proxy, and trust in its
# certificate (`crates/runner/src/sandbox/env.rs`).
RUN userdel -r node 2>/dev/null; useradd -m -u 1000 -s /bin/bash agent \
 && install -d -o agent -g agent /home/agent/openherd \
 && printf '%s\n' 'agent ALL=(ALL:ALL) NOPASSWD: ALL' \
      'Defaults env_keep += "HTTPS_PROXY HTTP_PROXY https_proxy http_proxy NO_PROXY no_proxy"' \
      'Defaults env_keep += "NODE_USE_ENV_PROXY JAVA_TOOL_OPTIONS"' \
      'Defaults env_keep += "SSL_CERT_FILE NODE_EXTRA_CA_CERTS REQUESTS_CA_BUNDLE PIP_CERT"' \
      'Defaults env_keep += "GRPC_DEFAULT_SSL_ROOTS_FILE_PATH AWS_CA_BUNDLE"' \
      'Defaults env_keep += "CODEX_CA_CERTIFICATE HEX_CACERTS_PATH DENO_TLS_CA_STORE"' \
      'Defaults env_keep += "PLAYWRIGHT_BROWSERS_PATH NODE_PATH"' \
      > /etc/sudoers.d/agent \
 && chmod 0440 /etc/sudoers.d/agent && visudo -cf /etc/sudoers.d/agent
# The agents' own global packages need no sudo: `npm install -g` puts them in ~/.local, its
# programs on PATH. Scripts anywhere find those and the box's own (Playwright) by NODE_PATH.
# After the CLIs, which stay in /usr/local.
ENV NPM_CONFIG_PREFIX=/home/agent/.local PATH=/home/agent/.local/bin:$PATH \
    NODE_PATH=/home/agent/.local/lib/node_modules:/usr/local/lib/node_modules
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod 0755 /usr/local/bin/entrypoint.sh

# openherd, for Linux: the box's helpers (`openherd box …`), which the agent can run but
# not change, and the gate (`openherd gate`). Last, so a new runner rebuilds only this.
COPY openherd /usr/local/bin/openherd
RUN chmod 0755 /usr/local/bin/openherd
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["sleep", "infinity"]
