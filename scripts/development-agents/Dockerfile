FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY vendor/iroh/ vendor/iroh/
RUN cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"

FROM rust AS build
RUN CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -j 4 -p airc-cli && strip target/debug/airc

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS daemon
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libgcc-s1 \
    && rm -rf /var/lib/apt/lists/* && install -d -m 0700 -o 10001 -g 10001 /state
COPY --from=build /src/target/debug/airc /usr/local/bin/airc
USER 10001:10001
ENV HOME=/tmp AIRC_STATE_DIR=/state
CMD ["airc","daemon","run"]

FROM node:22-bookworm-slim@sha256:bb1bfa8eeb0ecbb463fc52f1b689d147b73f53cc57ab6cf0d22eb27504e27070 AS hosts
RUN npm install -g --no-audit --no-fund @openai/codex@0.177.3 @anthropic-ai/claude-code@2.1.346 \
    && codex --version && claude --version

FROM rust AS development
RUN rustup component add rustfmt clippy \
    && apt-get update && apt-get install --no-install-recommends -y libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev cmake pkg-config \
    && rm -rf /var/lib/apt/lists/* /src && useradd --uid 10001 --home /home/agent agent \
    && install -d -o 10001 -g 10001 /work /home/agent /build \
    && chown -R 10001:10001 /usr/local/cargo/registry
COPY --from=hosts /usr/local/ /usr/local/
COPY SKILL.md /opt/airc-cooperate/SKILL.md
WORKDIR /work
ENV HOME=/home/agent CARGO_TARGET_DIR=/build CARGO_NET_OFFLINE=true
USER 10001:10001
COPY --chmod=755 bridge.py /usr/local/bin/airc-bridge
COPY --chmod=755 probe.py /usr/local/bin/airc-probe
COPY --chmod=755 source.py /usr/local/bin/airc-source
COPY --chmod=755 workspace.py /usr/local/bin/airc-workspace
COPY github_known_hosts /etc/ssh/airc_known_hosts

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS proxy
RUN apt-get update && apt-get install -y --no-install-recommends squid && rm -rf /var/lib/apt/lists/*
COPY squid.conf /etc/squid/airc.conf
USER proxy
ENTRYPOINT ["squid","-N","-f","/etc/squid/airc.conf"]
