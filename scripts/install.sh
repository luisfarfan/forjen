#!/bin/sh
# Installs a pinned FORJEN release into ~/.local/bin (or $FORJEN_BIN_DIR), after verifying its checksum.
#
#   scripts/install.sh v0.2.0
#   FORJEN_SHA256=<sha256 of the archive for this platform> scripts/install.sh v0.2.0
#
# The archive is checked against the checksum its release publishes. With FORJEN_SHA256 it must also be
# the one the caller pinned: a release that was replaced does not install.
set -eu

version="${1:?usage: install.sh <version tag, e.g. v0.2.0>}"
repo="${FORJEN_REPO:-luisfarfan/forjen}"
dest="${FORJEN_BIN_DIR:-$HOME/.local/bin}"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Linux-x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-gnu" ;;
  *) echo "forjen: no release asset for $(uname -s) $(uname -m); build from source: cargo install --locked --path crates/forjen-cli" >&2; exit 1 ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
  sum() { sha256sum "$@"; }
else
  sum() { shasum -a 256 "$@"; }
fi

name="forjen-$version-$target"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for file in "$name.tar.gz" "$name.tar.gz.sha256"; do
  curl -fsSL --retry 3 --retry-delay 2 -o "$work/$file" "https://github.com/$repo/releases/download/$version/$file"
done
(cd "$work" && sum -c "$name.tar.gz.sha256" >/dev/null)
if [ -n "${FORJEN_SHA256:-}" ]; then
  got="$(sum "$work/$name.tar.gz" | cut -d' ' -f1)"
  test "$got" = "$FORJEN_SHA256" || { echo "forjen: $name.tar.gz is $got, not the pinned $FORJEN_SHA256: nothing was installed" >&2; exit 1; }
fi
tar -xzf "$work/$name.tar.gz" -C "$work"
mkdir -p "$dest"
install -m 0755 "$work/$name/forjen" "$dest/forjen"
echo "forjen $version installed in $dest/forjen"
"$dest/forjen" --version
