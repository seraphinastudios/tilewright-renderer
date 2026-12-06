#!/usr/bin/env bash
set -euo pipefail

repository=$(git rev-parse --show-toplevel)
cd "${repository}"

packages=${1:?usage: verify-packages.sh CRATE_DIRECTORY}
packages=$(realpath "${packages}")
version=$(cargo metadata --locked --offline --no-deps --format-version 1 \
  | jq -er '[.packages[].version] | unique | if length == 1 then .[0]
    else error("renderer crates do not share one version") end')
verification=$(mktemp -d /tmp/tilewright-renderer-crates.XXXXXX)
trap 'rm -rf -- "${verification}"' EXIT

# A failing command substitution stops the script; a failing process
# substitution would leave mapfile with an empty list and verify nothing.
crate_names=$(jq -er '.crates | if length > 0 then .[].name
  else error("the release policy lists no crates") end' policy/crate-release.json)
mapfile -t crates <<<"${crate_names}"

for crate in "${crates[@]}"; do
  tar -xzf "${packages}/${crate}-${version}.crate" -C "${verification}"
  # A reused published archive keeps the Cargo.lock of its own release, which
  # can pin versions absent from this run's offline cache. A library's
  # lockfile is not release content (docs/CRATE-RELEASE.md), so verify every
  # extracted crate against this revision's workspace lockfile instead. Only
  # the extracted copy changes; the staged archives stay byte-identical.
  install -m 0644 Cargo.lock "${verification}/${crate}-${version}/Cargo.lock"
done

python3 tools/check-font-crate.py "${packages}/tilewright-render-ui-${version}.crate"

patches=()
for crate in "${crates[@]}"; do
  patches+=(
    --config
    "patch.crates-io.${crate}.path='${verification}/${crate}-${version}'"
  )
done

export CARGO_TARGET_DIR="${verification}/target"
for crate in "${crates[@]}"; do
  cargo test --quiet --offline --all-features --no-run \
    --manifest-path "${verification}/${crate}-${version}/Cargo.toml" \
    "${patches[@]}"
done
