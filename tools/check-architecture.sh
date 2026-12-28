#!/usr/bin/env bash
set -euo pipefail

repository=$(git rev-parse --show-toplevel)
cd "${repository}"

metadata=$(mktemp /tmp/tilewright-renderer-architecture.XXXXXX)
actual=$(mktemp /tmp/tilewright-renderer-dependencies.XXXXXX)
trap 'rm -f -- "${metadata}" "${actual}"' EXIT
cargo metadata --locked --offline --all-features --format-version 1 >"${metadata}"

jq -S '
  . as $metadata
  | [$metadata.resolve.nodes[]
    | select(.id | startswith("path+file://"))
    | . as $node
    | ($metadata.packages[] | select(.id == $node.id) | .name) as $name
    | select($name | startswith("tilewright-"))
    | {key: $name,
       value: [$node.deps[].pkg as $id
         | $metadata.packages[] | select(.id == $id) | .name] | sort}]
  | from_entries
' "${metadata}" >"${actual}"

diff -u \
  <(jq -S '.crate_dependencies' policy/architecture.json) \
  "${actual}"

# Consumers, the editor and content parsers are never renderer dependencies,
# by source or, for registry packages, by name.
jq -e '
  (.forbidden_source_patterns | type == "array" and length > 0
    and all(.[]; type == "string" and length > 0))
  and (.browser_forbidden_packages | type == "array" and length > 0
    and all(.[]; type == "string" and length > 0))
  and (.forbidden_package_prefixes | type == "array" and length > 0
    and all(.[]; type == "string" and length > 0))
' policy/architecture.json >/dev/null

jq -e --slurpfile architecture policy/architecture.json '
  all(.packages[];
    (.source // "") as $source
    | .name as $name
    | all($architecture[0].forbidden_source_patterns[];
        . as $pattern | ($source | contains($pattern) | not))
      and all($architecture[0].forbidden_package_prefixes[];
        . as $prefix | ($name | startswith($prefix) | not)))
' "${metadata}" >/dev/null

# What only the command line needs never gets into the browser bundles, not even
# through another crate: the browser package has readers of its own.
jq -e --slurpfile architecture policy/architecture.json '
  . as $metadata
  | (reduce $metadata.resolve.nodes[] as $node ({}; .[$node.id] = [$node.deps[].pkg])) as $needs
  | {seen: [], next: [$metadata.packages[]
      | select(.source == null and .name == "tilewright-render-web") | .id]}
  | if .next == [] then error("tilewright-render-web is missing") else . end
  | until(.next == [];
      (.seen + .next) as $seen
      | {seen: $seen, next: ([.next[] | $needs[.][]] | unique - $seen)})
  | .seen as $seen
  | [$metadata.packages[] | select(.id as $id | $seen | index($id)) | .name] as $names
  | ($architecture[0].browser_forbidden_packages - ($architecture[0].browser_forbidden_packages - $names))
  | if . == [] then true else error("in the browser bundles: \(join(", "))") end
' "${metadata}" >/dev/null

if rg -n '\b(wgpu|sdl3)::' \
  crates/tilewright-scene crates/tilewright-render-api \
  crates/tilewright-render-resources crates/tilewright-render-ui; then
  echo "renderer-neutral crates expose a backend symbol" >&2
  exit 1
fi
