#!/usr/bin/env bash
set -euo pipefail

test -n "${RUNNER_TEMP:-}"
test -n "${GITHUB_PATH:-}"

# No MinGW cross compiler. The Windows cross-check in tools/validate.sh is a
# `cargo check` that excludes the SDL bridge: it links nothing for Windows,
# and the only C build in the locked graph (`cc`, through SDL's source build)
# is outside it, so the Rust target below is all it needs. MinGW was about
# 115 MB of this download and its slowest part whenever the mirror was slow.
#
# SDL's source build needs CMake, a C and C++ toolchain with make, and
# pkg-config, and xvfb-run needs xauth, which xvfb only recommends. The
# studio's own runners, where release.yml revalidates main, do not ship all
# of them, so they are listed here. GitHub-hosted images have the rest
# already; apt adds the distribution's CMake beside the image's own
# /usr/local/bin copy, which stays first on PATH.
sudo apt-get update
sudo apt-get install --no-install-recommends --yes \
  build-essential cmake \
  libasound2-dev libdbus-1-dev libdecor-0-dev \
  libdrm-dev libegl1-mesa-dev libgbm-dev libgl1-mesa-dev libgles2-mesa-dev \
  libibus-1.0-dev libpipewire-0.3-dev libpulse-dev libsndio-dev libudev-dev \
  liburing-dev libvulkan-dev libwayland-dev libx11-dev libxcursor-dev \
  libxext-dev libxfixes-dev libxi-dev libxkbcommon-dev libxrandr-dev \
  libxss-dev libxtst-dev mesa-vulkan-drivers pkgconf ripgrep xauth xvfb

install -d "${RUNNER_TEMP}/bin"
rustup toolchain install 1.97.1 --profile minimal --component clippy,rustfmt \
  --target wasm32-unknown-unknown --target x86_64-pc-windows-gnu

# The wasm-bindgen CLI must match the locked wasm-bindgen crate exactly;
# tools/build-web.sh checks that before building.
curl --fail --silent --show-error --location \
  https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.127/wasm-bindgen-0.2.127-x86_64-unknown-linux-musl.tar.gz \
  --output "${RUNNER_TEMP}/wasm-bindgen.tar.gz"
printf '%s  %s\n' 61d4a7dc85acfa0d2354ccc0b8361928c7e52a746d17f28ebaa795ed3dc1614a \
  "${RUNNER_TEMP}/wasm-bindgen.tar.gz" | sha256sum --check --strict
tar -xzf "${RUNNER_TEMP}/wasm-bindgen.tar.gz" -C "${RUNNER_TEMP}/bin" \
  --strip-components=1 wasm-bindgen-0.2.127-x86_64-unknown-linux-musl/wasm-bindgen

# cargo-deny checks advisories, licences, bans and sources in validate.sh;
# the same pinned release the editor's CI uses.
curl --fail --silent --show-error --location \
  https://github.com/EmbarkStudios/cargo-deny/releases/download/0.20.2/cargo-deny-0.20.2-x86_64-unknown-linux-musl.tar.gz \
  --output "${RUNNER_TEMP}/cargo-deny.tar.gz"
printf '%s  %s\n' 9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f \
  "${RUNNER_TEMP}/cargo-deny.tar.gz" | sha256sum --check --strict
tar -xzf "${RUNNER_TEMP}/cargo-deny.tar.gz" -C "${RUNNER_TEMP}/bin" \
  --strip-components=1 cargo-deny-0.20.2-x86_64-unknown-linux-musl/cargo-deny

curl --fail --silent --show-error --location \
  https://github.com/anchore/syft/releases/download/v1.50.0/syft_1.50.0_linux_amd64.tar.gz \
  --output "${RUNNER_TEMP}/syft.tar.gz"
printf '%s  %s\n' bf7b29ff57f06da30918266a0e1c2885a8f99784798d1bdb1628886aa015d788 \
  "${RUNNER_TEMP}/syft.tar.gz" | sha256sum --check --strict
tar -xzf "${RUNNER_TEMP}/syft.tar.gz" -C "${RUNNER_TEMP}/bin" syft

curl --fail --silent --show-error --location \
  https://github.com/aquasecurity/trivy/releases/download/v0.73.0/trivy_0.73.0_Linux-64bit.tar.gz \
  --output "${RUNNER_TEMP}/trivy.tar.gz"
printf '%s  %s\n' 2edd39da482bb4e9831962487b68f68e3928ec3137794757f54d00383d79547b \
  "${RUNNER_TEMP}/trivy.tar.gz" | sha256sum --check --strict
tar -xzf "${RUNNER_TEMP}/trivy.tar.gz" -C "${RUNNER_TEMP}/bin" trivy

printf '%s\n' "${HOME}/.cargo/bin" "${RUNNER_TEMP}/bin" >>"${GITHUB_PATH}"
