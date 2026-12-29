# Standalone Orgtree engine (docs/rust-engine/STANDALONE-ENGINE.md).
# Build from the repository root:
#   docker build -f standalone/Dockerfile -t orgtree-engine-standalone .
# Or use standalone/docker-compose.yml.
#
# The runtime image carries the engine and PostgreSQL only. Provider CLIs
# (Claude Code, Codex, ...) are in the "agents" variant built on this image
# (standalone/agents/Dockerfile, tag <version>-agents); or install them in a
# derived image, or use API-key/OpenRouter accounts.
#
# ENGINE_STAGE picks where the engine binary comes from: `build` (the default)
# compiles it below; the release CI (.github/workflows/build-standalone.yml)
# passes ENGINE_STAGE=prebuilt with `--build-context prebuilt=<folder holding
# orgtree-engine>`, so the image carries exactly the binary of the release's
# Linux archive. BuildKit builds only the stage the image needs.
ARG ENGINE_STAGE=build
FROM rust:1-bookworm AS build
WORKDIR /src
COPY engine/rs/Cargo.toml engine/rs/Cargo.lock engine/rs/
COPY engine/rs/orgtree-logged engine/rs/orgtree-logged
COPY engine/rs/orgtree-engine engine/rs/orgtree-engine
# A workspace member (the Windows relaunch helper, not built here): cargo
# loads every member to build any one of them.
COPY engine/rs/orgtree-installer-relaunch engine/rs/orgtree-installer-relaunch
COPY engine/rs/orgtree-backup engine/rs/orgtree-backup
# The Mail hub's routing crate, a path dependency in the engine/mailhub
# submodule (fetch it with `git submodule update --init engine/mailhub`). Its
# manifest inherits from the submodule's workspace manifest.
COPY engine/mailhub/Cargo.toml engine/mailhub/
COPY engine/mailhub/client/routing/Cargo.toml engine/mailhub/client/routing/
COPY engine/mailhub/client/routing/src engine/mailhub/client/routing/src
# Rust embeds templates/charters and the Changelog's release list with
# include_str!, and build.rs embeds the complete glossary and each stable
# release's notes. These are build inputs even though no UI is bundled.
COPY engine/docs/charters engine/docs/charters
COPY engine/docs/templates engine/docs/templates
COPY docs/skills docs/skills
COPY docs/releases.json docs/release-notes-*.md docs/
# The custom-apps example a template test parses with include_str!. The
# release build compiles no tests, but every include path is copied, so the
# stage never depends on where an include sits.
COPY docs/examples/apps/annotation-notes.orgtree-app docs/examples/apps/
# The langserver fixture a unit test reads with include_str! (same reason).
COPY tests/fixtures/langserver-context.json tests/fixtures/
ARG CARGO_BUILD_JOBS=1
ARG ORGTREE_BUILD_COMMIT=unknown
ARG CARGO_PROFILE_RELEASE_OPT_LEVEL=3
ARG CARGO_PROFILE_RELEASE_LTO=thin
ARG CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
RUN --mount=type=cache,target=/src/engine/rs/target \
    --mount=type=cache,target=/usr/local/cargo/registry \
    ORGTREE_RELEASE_BUILD=1 ORGTREE_BUILD_COMMIT="$ORGTREE_BUILD_COMMIT" \
    CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_INCREMENTAL=0 \
    CARGO_PROFILE_RELEASE_OPT_LEVEL="$CARGO_PROFILE_RELEASE_OPT_LEVEL" \
    CARGO_PROFILE_RELEASE_LTO="$CARGO_PROFILE_RELEASE_LTO" \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS="$CARGO_PROFILE_RELEASE_CODEGEN_UNITS" \
    cargo build --locked --release --jobs "$CARGO_BUILD_JOBS" \
    --manifest-path engine/rs/Cargo.toml -p orgtree-engine --bin orgtree-engine -p orgtree-backup --bin orgtree-backup \
 && cp engine/rs/target/release/orgtree-engine engine/rs/target/release/orgtree-backup /

FROM ${ENGINE_STAGE} AS engine

FROM debian:trixie-slim
# PostgreSQL refuses to run as root, and the engine starts it as its own
# child, so the whole image runs as an unprivileged user.
RUN apt-get update \
 && apt-get install -y --no-install-recommends postgresql-17 ca-certificates git tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --shell /usr/sbin/nologin orgtree \
 && mkdir -p /data && chown orgtree:orgtree /data
COPY --from=engine /orgtree-engine /orgtree-backup /usr/local/bin/
ARG ORGTREE_IMAGE_REVISION=unknown
ARG ORGTREE_IMAGE_VERSION=unknown
# The source label links the GHCR package to the repository.
# GHCR shows the description of the most recently pushed tag as the package
# page's text (no README), so the plain and agents images carry the same
# package-level description (at most 512 characters).
LABEL org.opencontainers.image.revision="$ORGTREE_IMAGE_REVISION" \
      org.opencontainers.image.version="$ORGTREE_IMAGE_VERSION" \
      org.opencontainers.image.source="https://github.com/Maurdekye/orgtree" \
      org.opencontainers.image.url="https://github.com/Maurdekye/orgtree" \
      org.opencontainers.image.documentation="https://github.com/Maurdekye/orgtree/blob/main/docs/standalone-engine.md#the-orgtree-engine-package" \
      org.opencontainers.image.title="orgtree-engine" \
      org.opencontainers.image.description="Runs Orgtree orgs headless, without the desktop app: the Orgtree engine with its own PostgreSQL 17 behind an authenticated HTTP, WebSocket and MCP API. Optional: the desktop app works without it. Tags <version> and latest are the plain engine; <version>-agents and latest-agents add Codex, Node.js, ssh, python3 and the Docker CLI, and install Claude Code on first start, for agents running inside. Docs: https://github.com/Maurdekye/orgtree/blob/main/docs/standalone-engine.md#the-orgtree-engine-package" \
      org.opencontainers.image.licenses="MIT"
USER orgtree
ENV ORGTREE_DATA=/data \
    ORGTREE_P03_PG_BIN=/usr/lib/postgresql/17/bin \
    ORGTREE_BIND=0.0.0.0 \
    ORGTREE_PORT=7430
VOLUME ["/data"]
EXPOSE 7430
# tini reaps orphaned children as PID 1; -s stays silent if the operator also
# sets init: true / --init; no -g so SIGTERM goes only to orgtree-engine
# (preserving graceful agent shutdown and pg_ctl stop).
ENTRYPOINT ["/usr/bin/tini", "-s", "--", "orgtree-engine", "standalone"]
