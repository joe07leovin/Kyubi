ARG RUST_VERSION
FROM rust:${RUST_VERSION}-bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/*
ARG RUST_VERSION
RUN rustup component add --toolchain ${RUST_VERSION} rustfmt clippy
RUN useradd --create-home kyubi-check
WORKDIR /workspace
ENV CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 KYUBI_SKIP_DOCKER_TESTS=1 \
    KYUBI_TEST_PLUGIN_PYTHON=/usr/bin/python3 CARGO_TARGET_DIR=/build CARGO_HOME=/cargo
