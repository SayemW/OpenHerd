# The OpenHerd agent box: a fresh sandbox with the agent CLIs, a browser and build tools, where
# the agents are admin (sudo) and nothing leaves but through the gate. The person's accounts and
# keys stay outside, at the gate, which runs from this image too, in a container of its own.

# Node 24.24.0 drops HTTPS requests that a proxy answers fast, as the gate does ("socket hang up",
# https://github.com/nodejs/node/issues/68144). Back to `node:24` once a release has the fix.
FROM node:24.23.0-bookworm-slim
# OpenHerd's: `openherd update` removes what older builds of the box leave, by this label.
LABEL openherd.box="1"

# Tools for the agents' own work: Python with venv and pip, a C toolchain, small everyday ones, and
# mise, which installs other languages when an agent needs one; sudo; tzdata, for the person's time
# zone (TZ); xauth, without which `xvfb-run` (Playwright's) doesn't start; and what puts the gate's
# certificate in the browser's store and Java's as the box starts (NSS's certutil, p11-kit). tmux
# is Debian's newer one: it gives emoji the width the agents' apps do, and tells every app of
# Shift+Enter.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git jq python3 python3-pip python3-venv build-essential unzip \
      cmake ninja-build pkg-config ripgrep fd-find sqlite3 git-lfs wget rsync zip file nano vim-tiny \
      procps util-linux dnsutils less sudo xauth libnss3-tools p11-kit tzdata \
 && install -d -m 0755 /etc/apt/keyrings \
 && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /etc/apt/keyrings/githubcli.gpg \
 && echo "deb [signed-by=/etc/apt/keyrings/githubcli.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list \
 && curl -fsSL https://mise.jdx.dev/gpg-key.pub -o /etc/apt/keyrings/mise.asc \
 && echo "deb [signed-by=/etc/apt/keyrings/mise.asc] https://mise.jdx.dev/deb stable main" > /etc/apt/sources.list.d/mise.list \
 && echo "deb http://deb.debian.org/debian bookworm-backports main" > /etc/apt/sources.list.d/backports.list \
 && apt-get update && apt-get install -y --no-install-recommends gh mise tmux/bookworm-backports \
 && rm -rf /var/lib/apt/lists/* \
 && ln -s /usr/bin/fdfind /usr/local/bin/fd && git lfs install --system
# Plain `pip install` works, as the agent (into ~/.local) and under sudo: the box is the agents'
# to change, so Debian's rule that keeps pip off the system's Python (PEP 668) is off.
RUN printf '[global]\nbreak-system-packages = true\n' > /etc/pip.conf
# Agents here install at the same time: one waits for the other, as `apt` does for a person.
RUN echo 'DPkg::Lock::Timeout "300";' > /etc/apt/apt.conf.d/90openherd
# What most Node and Python projects build and test with.
RUN npm install -g pnpm && npm cache clean --force && pip install --no-cache-dir uv ruff pytest

# A browser the agents drive: Playwright's Chromium and the libraries it needs, in a folder every
# agent shares and may add other versions to. Chromium goes through the gate as everything does
# (HTTPS_PROXY), and trusts it by the agent's NSS store, which the entrypoint fills. It's also the
# program `chromium`, which is how an agent looks for a browser; without Chromium's own sandbox, as
# Playwright runs it: that needs rights the box doesn't give, and the box is the sandbox.
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/playwright
RUN npm install -g playwright && playwright install --with-deps chromium \
 && chown -R 1000:1000 /opt/playwright && npm cache clean --force && rm -rf /var/lib/apt/lists/* \
 && chrome=$(NODE_PATH=/usr/local/lib/node_modules node -p 'require("playwright").chromium.executablePath()') \
 && test -x "$chrome" \
 && printf '#!/bin/sh\nexec %s --no-sandbox "$@"\n' "$chrome" > /usr/local/bin/chromium \
 && chmod 0755 /usr/local/bin/chromium

# The agents' apps: only those that agents on this computer run. FRESH is new in every build, which
# gets their newest versions.
ENV COPILOT_CACHE_HOME=/opt/copilot
COPY install-apps.sh /usr/local/bin/install-apps
ARG APPS
ARG FRESH
RUN : "$FRESH" && chmod 0755 /usr/local/bin/install-apps && install-apps $APPS

# Defaults the agent may change in its own config.
COPY grok-managed.toml /etc/grok/managed_config.toml
COPY opencode.json /etc/opencode/opencode.json
COPY tmux.conf /etc/tmux.conf
RUN chmod 0644 /etc/grok/* /etc/opencode/* /etc/tmux.conf && chmod 0755 /etc/grok /etc/opencode
# Git reaches GitHub over HTTPS, through the gate: the box has no SSH and no route for it. Links
# written for SSH, as submodules' often are, go over HTTPS instead.
RUN git config --system url."https://github.com/".insteadOf "git@github.com:" \
 && git config --system --add url."https://github.com/".insteadOf "ssh://git@github.com/"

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
# What mise installs is in the home too, on PATH by its shims; also in a login shell, which sets
# PATH anew. After the CLIs, which stay in /usr/local.
RUN echo 'PATH=/home/agent/.local/share/mise/shims:$PATH' > /etc/profile.d/mise.sh
ENV NPM_CONFIG_PREFIX=/home/agent/.local \
    PATH=/home/agent/.local/bin:/home/agent/.local/share/mise/shims:$PATH \
    NODE_PATH=/home/agent/.local/lib/node_modules:/usr/local/lib/node_modules
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod 0755 /usr/local/bin/entrypoint.sh

# openherd, for Linux: the box's helpers (`openherd box …`), which the agent can run but
# not change, and the gate (`openherd gate`).
COPY openherd /usr/local/bin/openherd
RUN chmod 0755 /usr/local/bin/openherd
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["sleep", "infinity"]
