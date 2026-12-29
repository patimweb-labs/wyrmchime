FROM docker.io/library/rust:1.100-slim-trixie AS build
# Weniger gleichzeitige Compiler schonen einen kleinen Server.
ARG JOBS=2
ENV CARGO_BUILD_JOBS=$JOBS
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake g++ libopus-dev make perl pkg-config \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY crates crates
# Erst nur die Abhängigkeiten: Diese Schicht bleibt, solange Cargo.lock bleibt.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
 && cargo build --release --no-default-features --features transcript --locked \
 && rm -rf src
COPY src src
COPY assets/lang.tsv assets/Inter-Regular.ttf assets/Inter-SemiBold.ttf assets/lucide.ttf assets/icon.png \
     assets/emoji.tsv assets/AlegreyaSans-Medium.ttf assets/AlegreyaSans-ExtraBold.ttf assets/PlexMono-Regular.ttf assets/PlexMono-SemiBold.ttf assets/Spectral-Medium.ttf assets/Spectral-Bold.ttf assets/
RUN touch src/main.rs src/lib.rs \
 && cargo build --release --no-default-features --features transcript --locked

FROM docker.io/library/debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends libopus0 libstdc++6 \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/wyrmchime /usr/local/bin/wyrmchime
RUN mkdir /data && chown 10001:10001 /data && chmod 700 /data
USER 10001:10001
EXPOSE 7443/udp 7443/tcp
ENTRYPOINT ["/usr/local/bin/wyrmchime","server","[::]:7443","/data/einladung.wc"]
