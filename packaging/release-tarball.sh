#!/usr/bin/env bash
# Pack a finished `cargo build --release` into the archive a GitHub release
# ships and `sticky-pad-bin` installs:
#
#   dist/sticky-pad-<version>-<arch>-linux.tar.gz
#     sticky-pad-<version>-<arch>-linux/
#       sticky-pad  sticky-pad-toggle  LICENSE  README.md  CHANGELOG.md  hypr.lua
#       docs/   the pages and images that README.md links to
#
# The version comes from Cargo.toml, the only place it is written.
# usage: packaging/release-tarball.sh [arch]   (default: uname -m)
set -euo pipefail

cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
arch="${1:-$(uname -m)}"
name="sticky-pad-${version}-${arch}-linux"
binary="target/release/sticky-pad"

[ -n "$version" ] || { echo "release-tarball: no version in Cargo.toml" >&2; exit 1; }
[ -x "$binary" ] || { echo "release-tarball: build $binary first" >&2; exit 1; }

stage="dist/stage/$name"
rm -rf "dist/stage" "dist/$name.tar.gz"
mkdir -p "$stage"

install -m755 "$binary" "$stage/sticky-pad"
install -m755 bin/sticky-pad-toggle "$stage/sticky-pad-toggle"
install -m644 LICENSE README.md CHANGELOG.md "$stage/"
install -m644 contrib/hypr.lua "$stage/hypr.lua"
cp -r docs "$stage/docs"

# Fixed owner, order, and timestamps, so the archive depends only on its files.
mtime="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$mtime" \
  -C dist/stage -cf - "$name" | gzip -9n >"dist/$name.tar.gz"
rm -rf dist/stage

echo "dist/$name.tar.gz"
