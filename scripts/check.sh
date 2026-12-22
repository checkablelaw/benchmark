#!/usr/bin/env bash
# Everything CI checks, in one command. It needs no network, no engine and no secret: the replies come
# from a recording about synthetic Sources. It needs Linux, jq, the pinned Rust toolchain and a git
# clone with its whole history, which scripts/scan-history.sh reads.
#
# usage: scripts/check.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

scripts/test-scan-history.sh
scripts/scan-history.sh

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline

scripts/build-fixtures.sh "$tmp/fixtures"
for name in synthetic-nl synthetic-eu; do
    diff -r "$tmp/fixtures/$name/package" "fixtures/$name/package"
done
echo "the fixtures are what scripts/build-fixtures.sh builds"

cargo build --release --locked --offline
for n in 1 2; do
    target/release/checkable-benchmark run --suite suite.json --recording recordings/engine-728f1f8.json \
        --base base/synthetic.json --base-sha256 "$(cut -d' ' -f1 base/synthetic.json.sha256)" \
        --date 2026-01-01 --out "$tmp/run-$n" >/dev/null
done
diff -r "$tmp/run-1" "$tmp/run-2"
echo "two runs gave the same bytes, and the base holds"
