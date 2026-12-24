FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends libhackrf-dev librtlsdr-dev libopus-dev libcurl4-openssl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
RUN cargo build --locked --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates ffmpeg libhackrf0 librtlsdr0 libopus0 libcurl4 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/turbine /usr/local/bin/
WORKDIR /receiver
ENTRYPOINT ["turbine","-config","/receiver/turbine.yaml"]
