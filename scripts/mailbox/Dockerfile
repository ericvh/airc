FROM rust:1.100.1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY vendor/iroh/ vendor/iroh/
RUN cargo build --locked --release -p airc-cli

FROM debian:bookworm-slim
RUN apt-get update && apt-get install --no-install-recommends -y ca-certificates libgcc-s1 \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -m 0700 -o 65532 -g 65532 /var/lib/airc-mailbox \
    && touch /var/lib/airc-mailbox/.volume \
    && chown 65532:65532 /var/lib/airc-mailbox/.volume
COPY --from=build /src/target/release/airc /usr/local/bin/airc
USER 65532:65532
VOLUME ["/var/lib/airc-mailbox"]
ENTRYPOINT ["airc", "--state-dir", "/var/lib/airc-mailbox", "--json", "--no-input", "mailbox", "run"]
