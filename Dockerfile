# syntax=docker/dockerfile:1

# --- Frontend ------------------------------------------------------------
FROM node:20-slim AS web
WORKDIR /src

# The lockfile alone first, so a change to the app's own source doesn't
# reinstall every package.
COPY web/package.json web/package-lock.json ./
RUN npm ci

COPY web/ ./
RUN npm run build

# --- Server --------------------------------------------------------------
FROM rust:1.98-slim-trixie AS server
WORKDIR /src

# Dependencies are built against a stub main first, so editing the app's own
# source reuses this layer instead of recompiling every crate.
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src

COPY server/ ./
# The stub's build output is newer than the real source's checkout time, so
# cargo has to be told the crate itself changed.
RUN touch src/main.rs && cargo build --release --locked

# --- Runtime -------------------------------------------------------------
FROM debian:trixie-slim
# TLS roots are compiled into the binary (webpki-roots), so the image needs no
# ca-certificates package.
RUN useradd --system --uid 10001 --no-create-home halflife
COPY --from=server /src/target/release/halflife /usr/local/bin/halflife
COPY --from=web /src/dist /app/web

WORKDIR /app
ENV STATIC_DIR=/app/web
USER halflife
# 8080 serves the app; 9100 serves /metrics and /readyz and should be
# published nowhere.
EXPOSE 8080 9100
ENTRYPOINT ["halflife"]
