# Linux host for the bubblewrap helper sandbox rehearsal. From the repository
# root:
#
#   docker build -f scripts/helper-sandbox/bwrap.Dockerfile -t airc-helper-bwrap .
#   docker run --rm --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
#       --security-opt systempaths=unconfined airc-helper-bwrap
#
# The container stands in for a Linux host: the daemon, the primary MCP
# connection, and the launchers run in it, and bubblewrap isolates each helper
# process inside it. Docker's default seccomp and AppArmor profiles refuse the
# user namespaces that bubblewrap creates, and its masked /proc paths prevent
# bubblewrap from mounting /proc in the new PID namespace, hence the three
# options. A Linux host without Docker needs none of them.
FROM rust:1.100-bookworm AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build -p airc-cli && cp target/debug/airc /usr/local/bin/airc

FROM python:3.13-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends bubblewrap procps \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home tester
COPY --from=build /usr/local/bin/airc /usr/local/bin/airc
COPY scripts/helper-isolation-test.py /opt/airc/helper-isolation-test.py
COPY scripts/helper-sandbox /opt/airc/helper-sandbox
USER tester
WORKDIR /home/tester
CMD ["python3", "/opt/airc/helper-isolation-test.py", "--sandbox", "bwrap", "--airc", "/usr/local/bin/airc"]
