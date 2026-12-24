# syntax=docker/dockerfile:1
FROM rust:1-bookworm AS rust
WORKDIR /src
COPY backend/Cargo.toml backend/Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' >src/main.rs
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -j 3
COPY backend/src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    touch src/main.rs && cargo build --locked --release -j 3 && cp target/release/norasector /norasector

FROM node:22-bookworm-slim AS web-build
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
ARG WEB_OVERLAY=web
COPY ${WEB_OVERLAY}/ ./
ARG VITE_API_URL
ARG VITE_API_KEY
ARG VITE_CARTO_KEY
ARG VITE_RECORDING_HOST
ARG VITE_PLAYBACK_HOST
RUN npm run build

FROM nginx:alpine AS web
COPY support/docker/build/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=web-build /web/dist /usr/share/nginx/html

FROM debian:bookworm-slim AS backend
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates wireguard-tools iproute2 util-linux \
    && rm -rf /var/lib/apt/lists/* && mkdir -p /data && chown 10001:10001 /data
WORKDIR /app
COPY --from=rust /norasector /usr/local/bin/
COPY --chmod=755 support/scripts/run_backend.sh /usr/local/bin/
ARG CATALOG=config/example
COPY ${CATALOG}/ config/default/
ENV CONFIG_DIR=/app/config/default
ENV RECORDING_DIR=/data
ENTRYPOINT ["run_backend.sh"]

FROM backend AS home
COPY --from=web-build /web/dist ./web
ENV WEB_DIR=/app/web
EXPOSE 8090 8642/udp 8181/udp
