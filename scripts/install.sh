#!/bin/sh
# Installs a FORJEN release, verified, in the standalone layout that `forjen self update` manages:
#
#   ~/.local/lib/forjen/<version>/forjen      the binary of each version (current and previous are kept)
#   ~/.local/bin/forjen -> ../lib/forjen/<version>/forjen
#
#   scripts/install.sh                   # the latest release
#   scripts/install.sh v0.6.0            # a pinned one
#   FORJEN_SHA256=<sha256 of the archive for this platform> scripts/install.sh v0.6.0
#
# The archive is checked against the SHA256SUMS its release publishes (the archive's own .sha256 for
# releases before 0.6.0). With FORJEN_SHA256 it must also be the one the caller pinned: a release that was
# replaced does not install. When `gh` is on PATH, the build provenance of releases from 0.6.0 on is checked
# with `gh attestation verify` (required with FORJEN_REQUIRE_ATTESTATION=1).
#
# FORJEN_PREFIX (default ~/.local) places lib/ and bin/; FORJEN_BIN_DIR places the link alone.
# FORJEN_RELEASE_API and FORJEN_RELEASE_DOWNLOAD point at another copy of the releases (a mirror, file://).
set -eu

repo="${FORJEN_REPO:-luisfarfan/forjen}"
prefix="${FORJEN_PREFIX:-$HOME/.local}"
lib="$prefix/lib/forjen"
bin="${FORJEN_BIN_DIR:-$prefix/bin}"
api="${FORJEN_RELEASE_API:-https://api.github.com/repos/$repo/releases}"
download="${FORJEN_RELEASE_DOWNLOAD:-https://github.com/$repo/releases/download}"

fail() { echo "forjen: $*: nothing was installed" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Linux-x86_64) target="x86_64-unknown-linux-gnu" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-gnu" ;;
  *) fail "no release asset for $(uname -s) $(uname -m); build from source: cargo install --locked --path crates/forjen-cli" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
  sum() { sha256sum "$@"; }
else
  sum() { shasum -a 256 "$@"; }
fi

tag="${1:-}"
if [ -z "$tag" ]; then
  tag="$(curl -fsSL --retry 3 --retry-delay 2 -H 'Accept: application/vnd.github+json' "$api/latest" \
    | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
  [ -n "$tag" ] || fail "the latest release could not be looked up at $api/latest"
fi
case "$tag" in v*) ;; *) tag="v$tag" ;; esac
version="${tag#v}"
name="forjen-$tag-$target"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
get() { curl -fsSL --retry 3 --retry-delay 2 -o "$work/$1" "$download/$tag/$1"; }

get "$name.tar.gz" || fail "$name.tar.gz could not be downloaded from $download/$tag"
if get SHA256SUMS 2>/dev/null; then
  sums="$work/SHA256SUMS"
else
  get "$name.tar.gz.sha256" || fail "release $tag publishes neither SHA256SUMS nor $name.tar.gz.sha256"
  sums="$work/$name.tar.gz.sha256"
fi
wanted="$(awk -v f="$name.tar.gz" '{ n = $2; sub(/^\*/, "", n); sub(/.*\//, "", n); if (n == f) { print $1; exit } }' "$sums")"
[ -n "$wanted" ] || fail "the checksums of $tag do not name $name.tar.gz"
got="$(sum "$work/$name.tar.gz" | cut -d' ' -f1)"
[ "$got" = "$wanted" ] || fail "$name.tar.gz is $got, and its release publishes $wanted"
if [ -n "${FORJEN_SHA256:-}" ]; then
  [ "$got" = "$FORJEN_SHA256" ] || fail "$name.tar.gz is $got, not the pinned $FORJEN_SHA256"
fi

attested=yes
case "$version" in 0.[0-5].* | 0.[0-5]) attested=no ;; esac
# `gh` must be signed in to fetch an attestation; one that is not cannot check it (that refuses nothing).
if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1 \
  && { [ "$attested" = yes ] || [ "${FORJEN_REQUIRE_ATTESTATION:-}" = 1 ]; }; then
  gh attestation verify "$work/$name.tar.gz" --repo "$repo" >/dev/null || fail "gh attestation verify refused $name.tar.gz"
  echo "forjen: build provenance verified (gh attestation verify)"
elif [ "${FORJEN_REQUIRE_ATTESTATION:-}" = 1 ]; then
  fail "FORJEN_REQUIRE_ATTESTATION=1 and gh is not on PATH or not signed in"
fi

tar -xzf "$work/$name.tar.gz" -C "$work"
"$work/$name/forjen" --version | grep -q "$version" || fail "the binary of $tag does not answer --version with $version"

mkdir -p "$lib" "$bin"
staged="$lib/.$version.new.$$"
rm -rf "$staged" && mkdir -p "$staged"
install -m 0755 "$work/$name/forjen" "$staged/forjen"
rm -rf "$lib/$version" && mv "$staged" "$lib/$version"
# The link moves in one rename: a reader sees the old version or the new one, never none.
ln -s "$lib/$version/forjen" "$bin/.forjen.link.$$"
mv -f "$bin/.forjen.link.$$" "$bin/forjen"
echo "forjen $tag installed in $lib/$version, linked from $bin/forjen"
"$bin/forjen" --version
case ":$PATH:" in *":$bin:"*) ;; *) echo "forjen: add $bin to PATH" ;; esac
