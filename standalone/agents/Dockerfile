# The "agents" variant of the standalone engine image: the plain image plus
# what agents need to run in it (docs/standalone-engine.md, "The agents image"):
#   - Codex CLI (@openai/codex, Apache-2.0), pinned, in the image;
#   - Claude Code, pinned: by default NOT in the image. Its licence reserves
#     all rights, so the image carries only an integrity-pinned lockfile and
#     the entrypoint installs exactly that version from npm on the first start
#     (CLAUDE_CODE_INSTALL=first-start). CLAUDE_CODE_INSTALL=image puts it in
#     the image instead, for a publisher whose Anthropic terms allow that;
#   - the Antigravity CLI (agy), pinned: NEVER in the image (its terms grant no
#     redistribution). The entrypoint downloads exactly the pinned release
#     tarball from GitHub on the first start, checks its SHA-256 and unpacks it
#     onto the data volume (AGY_INSTALL=first-start; AGY_INSTALL=off skips it);
#   - Node.js (for the CLIs' npm packages), the OpenSSH client with a
#     git-over-ssh default, python3, curl and the Docker CLI;
#   - auto-update off for both CLIs, and a healthcheck that needs no Node.js.
# Built on the plain image of the same release, so the engine is the same
# binary (the release CI checks its hash):
#   docker build -f standalone/agents/Dockerfile \
#     --build-arg BASE=ghcr.io/maurdekye/orgtree-engine:<version> standalone/agents
ARG BASE=ghcr.io/maurdekye/orgtree-engine:latest
ARG NODE_IMAGE=node:22.23.4-trixie-slim

FROM ${NODE_IMAGE} AS node

FROM ${BASE}
USER root
ARG CLAUDE_CODE_VERSION=2.1.322
ARG CODEX_VERSION=0.167.1
ARG CLAUDE_CODE_INSTALL=first-start
# agy 1.6.1, agy_cli_linux_x64.tar.gz (glibc), sha256 from the GitHub release's digest.
# Never below the engine's MIN_AGY_ACP_VERSION: older ones give Gemini agents no sound,
# no pictures and no compacting (tests/standalone-agents-antigravity.test.mjs)
ARG AGY_VERSION=1.6.1
ARG AGY_SHA256=773d7e6bdcd48d5d522e09ffa100b56d3247a95d570f41ad72fe4ce4dd2f963b
ARG AGY_INSTALL=first-start
# Node.js and npm from the official image (Debian's nodejs is 20; Claude Code needs 22+)
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
COPY agents-entrypoint.sh /usr/local/bin/orgtree-agents-entrypoint
COPY healthcheck.sh /usr/local/bin/orgtree-healthcheck
RUN set -eux; \
    ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm; \
    ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx; \
    apt-get update; \
    apt-get install -y --no-install-recommends openssh-client python3 curl docker-cli; \
    rm -rf /var/lib/apt/lists/*; \
    chmod 0755 /usr/local/bin/orgtree-agents-entrypoint /usr/local/bin/orgtree-healthcheck; \
    # git over SSH out of the box: GitHub's published host keys are preinstalled (the
    # RUN after this one); other
    # hosts are accepted on first use and remembered in ~/.ssh/known_hosts (HOME is on
    # the data volume); a changed key is still refused. Keys go in ~/.ssh as usual.
    printf 'Host *\n    StrictHostKeyChecking accept-new\n' > /etc/ssh/ssh_config.d/50-orgtree.conf; \
    # Codex: in the image, root-owned (it cannot update itself)
    npm install -g --no-fund --no-audit "@openai/codex@${CODEX_VERSION}"; \
    codex="$(find /usr/local/lib/node_modules/@openai/codex -type f -name codex -path '*/vendor/*' -perm -u+x | head -n1)"; \
    test -n "$codex"; ln -s "$codex" /usr/local/bin/codex-native; \
    # Claude Code: an integrity-pinned lockfile (metadata only, no package bytes) ...
    mkdir -p /opt/orgtree/claude-code; cd /opt/orgtree/claude-code; \
    printf '{"name":"orgtree-claude-code","private":true,"dependencies":{"@anthropic-ai/claude-code":"%s"}}\n' "$CLAUDE_CODE_VERSION" > package.json; \
    npm install --package-lock-only --no-fund --no-audit; \
    grep -q '"integrity"' package-lock.json; \
    # ... and, only when asked, the package itself
    if [ "$CLAUDE_CODE_INSTALL" = image ]; then \
      npm ci --no-fund --no-audit; ln -s /opt/orgtree/claude-code/node_modules/.bin/claude /usr/local/bin/claude; \
    else \
      ln -s /data/agent-tools/claude-code/node_modules/.bin/claude /usr/local/bin/claude; \
    fi; \
    # Antigravity: only a link to where the first start unpacks the pinned release
    ln -s /data/agent-tools/agy/antigravity /usr/local/bin/agy; \
    printf 'CLAUDE_CODE_VERSION=%s\nCODEX_VERSION=%s\nCLAUDE_CODE_INSTALL=%s\nAGY_VERSION=%s\nAGY_SHA256=%s\n' \
      "$CLAUDE_CODE_VERSION" "$CODEX_VERSION" "$CLAUDE_CODE_INSTALL" "$AGY_VERSION" "$AGY_SHA256" > /opt/orgtree/agents.env; \
    rm -rf /root/.npm /tmp/*; \
    mkdir -p /data/home; chown -R orgtree:orgtree /data
# GitHub's SSH host keys, from api.github.com. This RUN does nothing else, because it is
# the one that can read the secret: no package manager and no package's script runs in
# it. The secret is optional and is mounted for this RUN only, never in a layer: one
# line, "Authorization: Bearer <token>". CI passes the workflow's token
# (build-standalone-agents.yml), because anonymous requests are limited per address and
# a shared runner's address can be over the limit (HTTP 403, release test run
# 44482893173). A build without the secret asks anonymously. curl reads the header from
# the file, so the token is not on a command line.
RUN --mount=type=secret,id=github_api_header set -eux; \
    auth=/run/secrets/github_api_header; \
    curl -fsS --retry 3 --retry-delay 5 $([ -s "$auth" ] && echo "-H @$auth") https://api.github.com/meta | python3 -c 'import json,sys; [print("github.com", k) for k in json.load(sys.stdin)["ssh_keys"]]' > /etc/ssh/ssh_known_hosts; \
    test -s /etc/ssh/ssh_known_hosts
# The same package-level description as the plain image: GHCR shows the
# last pushed tag's description on the package page.
LABEL org.opencontainers.image.title="orgtree-engine (agents)" \
      org.opencontainers.image.description="Runs Orgtree orgs headless, without the desktop app: the Orgtree engine with its own PostgreSQL 17 behind an authenticated HTTP, WebSocket and MCP API. Optional: the desktop app works without it. Tags <version> and latest are the plain engine; <version>-agents and latest-agents add Codex, Node.js, ssh, python3 and the Docker CLI, and install Claude Code on first start, for agents running inside. Docs: https://github.com/Maurdekye/orgtree/blob/main/docs/standalone-engine.md#the-orgtree-engine-package" \
      org.opencontainers.image.url="https://github.com/Maurdekye/orgtree" \
      org.opencontainers.image.documentation="https://github.com/Maurdekye/orgtree/blob/main/docs/standalone-engine.md#the-orgtree-engine-package" \
      dev.orgtree.claude-code.version="${CLAUDE_CODE_VERSION}" \
      dev.orgtree.claude-code.install="${CLAUDE_CODE_INSTALL}" \
      dev.orgtree.codex.version="${CODEX_VERSION}" \
      dev.orgtree.agy.version="${AGY_VERSION}" \
      dev.orgtree.agy.install="${AGY_INSTALL}"
USER orgtree
# HOME on the data volume: the default ~/.claude, ~/.codex, ~/.ssh and
# ~/.gitconfig survive a new container, and so does Antigravity's file
# sign-in (~/.gemini/antigravity-cli; no D-Bus here, so agy keeps it in a
# file). Auto-update off for the CLIs.
ENV HOME=/data/home \
    ORGTREE_CLAUDE_BIN=/usr/local/bin/claude \
    ORGTREE_CODEX_BIN=/usr/local/bin/codex-native \
    CLAUDE_CODE_VERSION=${CLAUDE_CODE_VERSION} \
    CODEX_VERSION=${CODEX_VERSION} \
    DISABLE_AUTOUPDATER=1 \
    AGY_CLI_DISABLE_AUTO_UPDATE=true \
    AGY_VERSION=${AGY_VERSION} \
    AGY_INSTALL=${AGY_INSTALL} \
    NPM_CONFIG_UPDATE_NOTIFIER=false
HEALTHCHECK --interval=30s --timeout=5s --start-period=120s --retries=3 CMD ["orgtree-healthcheck"]
# /usr/bin/tini comes from the plain base image; agents-entrypoint.sh execs
# orgtree-engine in place so SIGTERM still reaches the engine directly.
ENTRYPOINT ["/usr/bin/tini", "-s", "--", "orgtree-agents-entrypoint"]
CMD ["standalone"]
