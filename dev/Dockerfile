# Development environment for Halflife: the Rust toolchain, Node, Postgres and
# Claude Code in one image, so the host needs none of them installed. This is
# not the release image (that is ../Dockerfile). See dev/README.md.

# Same base as the release build, so the compiler matches what ships.
FROM rust:1.98-slim-trixie

ARG UID=1000

# cmake and clang are here so a crate that wants them to build aws-lc-rs
# doesn't stop work later. Chromium is here headless, to screenshot the
# frontend from inside the container: there is no browser on the host side
# of this setup, and a phone-shaped page needs looking at. Postgres comes from the PostgreSQL project's own
# repository because Debian ships 17 and the deployment runs 18.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates curl git gnupg openssh-client less procps \
        build-essential pkg-config cmake clang libssl-dev \
        nodejs npm \
        chromium fonts-dejavu-core \
    && install -d /usr/share/postgresql-common/pgdg \
    && curl -fsSL -o /usr/share/postgresql-common/pgdg/apt.postgresql.org.asc \
        https://www.postgresql.org/media/keys/ACCC4CF8.asc \
    && echo "deb [signed-by=/usr/share/postgresql-common/pgdg/apt.postgresql.org.asc] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends postgresql-18 postgresql-client-18 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt \
    && npm install -g @anthropic-ai/claude-code

# Same uid as the host user, so files written to the bind-mounted repo are
# owned by them and not by root.
RUN useradd --create-home --uid ${UID} dev
COPY halflife-pg halflife-demo /usr/local/bin/

USER dev
WORKDIR /work

# Everything that grows lives under the home directory, which the container
# should keep in a volume: cargo's cache, build output (kept out of the host's checkout), the
# local Postgres data, and Claude's login and memory.
ENV CARGO_HOME=/home/dev/.cargo \
    CARGO_TARGET_DIR=/home/dev/target \
    PATH=/home/dev/.cargo/bin:/usr/lib/postgresql/18/bin:$PATH

CMD ["bash"]
