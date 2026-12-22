FROM rust:1.100.1-bookworm AS build
RUN apt-get update && apt-get install --no-install-recommends -y pkg-config libxkbcommon-dev libx11-dev libgl1-mesa-dev libdbus-1-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY vendor/iroh/ vendor/iroh/
RUN cargo build --locked --release -p airc-cli -p airc-gui --bin airc --bin airc-gui

FROM debian:bookworm-slim
RUN apt-get update && apt-get install --no-install-recommends -y ca-certificates libgcc-s1 iproute2 iptables tcpdump jq procps \
      xvfb xdotool imagemagick x11-utils libgl1 libgl1-mesa-dri libegl1 libxkbcommon0 libxkbcommon-x11-0 libx11-xcb1 libxcursor1 libxrandr2 libxi6 dbus fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/airc /src/target/release/airc-gui /usr/local/bin/
ENTRYPOINT ["sleep", "infinity"]
