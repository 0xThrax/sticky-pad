#!/usr/bin/env bash
# Point both AUR packages at the published GitHub release for the version in
# Cargo.toml: set pkgver, download the release files to record their sha256
# sums, and regenerate .SRCINFO. Run it on Arch after the release workflow has
# published the release. It needs makepkg and updpkgsums (pacman-contrib).
#
# usage: packaging/aur/update.sh
set -euo pipefail

cd "$(dirname "$0")"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' ../../Cargo.toml | head -n 1)"
[ -n "$version" ] || { echo "update.sh: no version in Cargo.toml" >&2; exit 1; }

for pkg in sticky-pad sticky-pad-bin; do
  (
    cd "$pkg"
    current="$(sed -n 's/^pkgver=//p' PKGBUILD)"
    if [ "$current" != "$version" ]; then
      sed -i "s/^pkgver=.*/pkgver=$version/; s/^pkgrel=.*/pkgrel=1/" PKGBUILD
    fi
    updpkgsums
    makepkg --printsrcinfo >.SRCINFO
    rm -f -- ./*.tar.gz
  )
  echo "updated packaging/aur/$pkg for $version"
done
