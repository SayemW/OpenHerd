# One small image: the OpenHerd server. Migrations, page templates and
# static files are built into the binary.
#
# cargo-chef builds dependencies in their own cached layer, so a code-only
# change rebuilds just our crates.
FROM rust:1.100.0-slim-trixie AS chef
RUN cargo install cargo-chef --locked --version ^0.1
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked --bin openherd-server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/openherd-server /usr/local/bin/
USER nobody
CMD ["openherd-server"]
