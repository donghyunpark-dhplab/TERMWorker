# Release build environment for the Linux packages.
#
# Built on Ubuntu 22.04 so the binary needs glibc 2.35 at most: the packages then run on Ubuntu 22.04 and
# later (and other distributions of the same age). Used by build.sh; not needed for development.
# No webkit/GTK any more (the app is egui): only the compiler, libudev (serial ports) and the packaging tools.
FROM ubuntu:22.04

ARG UID=1000
ARG GID=1000
ARG RUST_VERSION=1.100.0
ARG NODE_VERSION=22.23.5
ARG CARGO_DEB_VERSION=3.8.0

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential pkg-config curl wget file ca-certificates xz-utils rsync git \
        libudev-dev binutils dpkg-dev \
    && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" \
        | tar -xJ -C /usr/local --strip-components=1

RUN groupadd -g "${GID}" twbuild && useradd -m -u "${UID}" -g "${GID}" twbuild
USER twbuild
ENV PATH=/home/twbuild/.cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}" \
    && cargo install cargo-deb --locked --version "${CARGO_DEB_VERSION}"

# Cache folders. Named volumes mounted here keep the build user's ownership.
RUN mkdir -p /home/twbuild/.cargo/registry /home/twbuild/.cache /home/twbuild/work
WORKDIR /home/twbuild/work
