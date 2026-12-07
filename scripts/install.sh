#!/bin/sh
# Installs a pinned FORJEN release into ~/.local/bin (or $FORJEN_BIN_DIR), after verifying its checksum.
#
#   scripts/install.sh v0.1.0
#
# While the repository is private the assets are fetched with the GitHub CLI (`gh auth login` first).
set -eu

version="${1:?usage: install.sh <version tag, e.g. v0.1.0>}"
repo="${FORJEN_REPO:-luisfarfan/forjen}"
dest="${FORJEN_BIN_DIR:-$HOME/.local/bin}"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Linux-x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-gnu" ;;
  *) echo "forjen: no release asset for $(uname -s) $(uname -m); build from source: cargo install --locked --path crates/forjen-cli" >&2; exit 1 ;;
esac

name="forjen-$version-$target"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

gh release download "$version" --repo "$repo" --dir "$work" --pattern "$name.tar.gz" --pattern "$name.tar.gz.sha256"
(cd "$work" && shasum -a 256 -c "$name.tar.gz.sha256")
tar -xzf "$work/$name.tar.gz" -C "$work"
mkdir -p "$dest"
install -m 0755 "$work/$name/forjen" "$dest/forjen"
echo "forjen $version installed in $dest/forjen"
"$dest/forjen" --version
