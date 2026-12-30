#!/bin/sh
# Perry installer — downloads the newest stable release from GitHub, or the one named
# Usage: curl -fsSL https://perryts.com/install.sh | sh
#    or: curl -fsSL https://perryts.com/install.sh | sh -s -- <version or tag>

set -eu

REPO="PerryTS/perry"
INSTALL_DIR="/usr/local/bin"
LIB_DIR="/usr/local/lib"

# Only show progress bars on interactive terminals
if [ -t 2 ]; then
  CURL_PROGRESS="--progress-bar"
  PV=""
  if command -v pv >/dev/null 2>&1; then
    PV="pv"
  fi
else
  CURL_PROGRESS="-fsS"
  PV=""
fi

# Detect platform
OS=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m)

case "$OS" in
  darwin) OS="macos" ;;
  linux)  OS="linux" ;;
  *)
    echo "Error: Unsupported OS: $OS"
    echo "See https://github.com/$REPO for manual install instructions."
    exit 1
    ;;
esac

case "$ARCH" in
  x86_64|amd64) ARCH="x86_64" ;;
  aarch64|arm64) ARCH="aarch64" ;;
  *)
    echo "Error: Unsupported architecture: $ARCH"
    exit 1
    ;;
esac

# Pick the glibc or the fully-static (musl) Linux build.
#
# The Linux glibc tarballs are built by .github/workflows/release-packages.yml
# in old-sysroot containers and checked for a glibc 2.31 symbol floor. This
# covers Ubuntu 20.04+, Debian 11+, RHEL 9+ and Amazon Linux 2023 natively. The
# musl tarball remains the fully-static fallback for older glibc and musl hosts.
#
# KEEP IN SYNC with the builder image and with GLIBC_BUILD_FLOOR in
# npm/perry/bin/detect.cjs.
GLIBC_FLOOR_MAJOR=2
GLIBC_FLOOR_MINOR=31

LIBC="glibc"
if [ "$OS" = "linux" ]; then
  if [ -f /etc/alpine-release ] || (ldd --version 2>&1 | head -1 | grep -qi musl); then
    LIBC="musl"
    echo "Detected musl libc — using the fully-static build."
    echo "(Note: the static build cannot build perry/ui GTK4 apps.)"
  else
    # getconf: "glibc 2.35". ldd: "ldd (Ubuntu GLIBC 2.35-0ubuntu3) 2.35".
    GLIBC_VER=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $2}')
    if [ -z "$GLIBC_VER" ]; then
      GLIBC_VER=$(ldd --version 2>/dev/null | head -1 | awk '{print $NF}')
    fi
    GLIBC_MAJOR=$(printf '%s' "$GLIBC_VER" | cut -d. -f1 | tr -cd '0-9')
    GLIBC_MINOR=$(printf '%s' "$GLIBC_VER" | cut -d. -f2 | tr -cd '0-9')
    # Unparseable (empty / non-numeric) → keep the glibc build. Guessing "too
    # old" for every host we can't read would push everyone onto the static
    # build, which cannot build perry/ui (GTK4) apps.
    if [ -n "$GLIBC_MAJOR" ] && [ -n "$GLIBC_MINOR" ]; then
      if [ "$GLIBC_MAJOR" -lt "$GLIBC_FLOOR_MAJOR" ] ||
        { [ "$GLIBC_MAJOR" -eq "$GLIBC_FLOOR_MAJOR" ] && [ "$GLIBC_MINOR" -lt "$GLIBC_FLOOR_MINOR" ]; }; then
        LIBC="musl"
        echo "Detected glibc ${GLIBC_VER} — older than the ${GLIBC_FLOOR_MAJOR}.${GLIBC_FLOOR_MINOR} the"
        echo "prebuilt glibc binary needs. Using the fully-static Linux build instead."
        echo "(Same compiler; it cannot build perry/ui GTK4 apps. See issue #6298.)"
      fi
    fi
  fi
fi

if [ "$LIBC" = "musl" ]; then
  ARTIFACT="perry-${OS}-${ARCH}-musl.tar.gz"
else
  ARTIFACT="perry-${OS}-${ARCH}.tar.gz"
fi

echo "Detecting platform: ${OS}/${ARCH} (${LIBC})"

# Without a version: the stable releases, newest first. Each tarball URL is
# probed, because a tag can be public before its files are, so `releases/latest`
# alone is not enough. The list alone is not either: a page of it can hold
# nightlies only. Stable tags are v<number>, and the loop asks for the flag of the
# one it takes, because a release can be marked as a prerelease by hand.
echo "Looking for a release with $ARTIFACT..."
API="https://api.github.com/repos/$REPO/releases"
case "${1:-}" in
  "") TAGS=$(
    { curl -fsSL "$API/latest" || true; curl -fsSL "$API?per_page=30"; } \
      | grep -o '"tag_name": *"v[0-9.]*"' | cut -d'"' -f4
  ) ;;
  [0-9]*) TAGS="v$1" ;;
  *) TAGS="$1" ;;
esac

LATEST=""
for tag in $TAGS; do
  url="https://github.com/$REPO/releases/download/$tag/$ARTIFACT"
  # -I = HEAD, -L = follow redirects, -o /dev/null + -w "%{http_code}"
  # gives just the final status. 200 (direct) and 302 (the GitHub release
  # download → S3 redirect, when followed lands on 200) both mean asset
  # present. We accept 200 only since -L was passed.
  # `curl -L -I` issues HEAD against each redirect hop; -w "%{http_code}"
  # then prints every hop's status concatenated (e.g. "404000" if the first
  # response is 404 and curl continues). The final hop's status is always
  # the last 3 chars; "200" there means "asset exists and downloads cleanly".
  status=$(curl -fsSLI -o /dev/null -w "%{http_code}" "$url" 2>/dev/null || echo "000")
  final="${status#"${status%???}"}"  # last 3 chars, POSIX-portable
  if [ "$final" = "200" ] &&
    { [ -n "${1:-}" ] || curl -fsSL "$API/tags/$tag" | grep '"prerelease": *false' >/dev/null; }; then
    LATEST="$tag"
    break
  fi
done

if [ -z "$LATEST" ]; then
  echo "Error: no $ARTIFACT in ${1:-any recent stable release}."
  echo "       Releases list: https://github.com/$REPO/releases"
  echo "       Try: npm install -g @perryts/perry  (always works)"
  exit 1
fi

echo "Using version: $LATEST"

URL="https://github.com/$REPO/releases/download/$LATEST/$ARTIFACT"

PERRY_INSTALL_TMP=$(mktemp -d)
trap 'rm -rf "$PERRY_INSTALL_TMP"' EXIT

echo "Downloading $ARTIFACT..."
START=$(date +%s 2>/dev/null || echo 0)
curl -fL $CURL_PROGRESS -o "$PERRY_INSTALL_TMP/perry.tar.gz" "$URL"
END=$(date +%s 2>/dev/null || echo 0)

if [ "$END" -gt "$START" ] && [ "$START" -gt 0 ]; then
  echo "  Done in $((END - START))s ($(ls -lh "$PERRY_INSTALL_TMP/perry.tar.gz" | awk '{print $5}'))"
fi

echo "Extracting..."
if [ -n "$PV" ]; then
  pv "$PERRY_INSTALL_TMP/perry.tar.gz" | tar xz -C "$PERRY_INSTALL_TMP"
else
  tar xzf "$PERRY_INSTALL_TMP/perry.tar.gz" -C "$PERRY_INSTALL_TMP"
fi

# Install binary
if [ -w "$INSTALL_DIR" ]; then
  cp "$PERRY_INSTALL_TMP/perry" "$INSTALL_DIR/perry"
  chmod 755 "$INSTALL_DIR/perry"
  # Install libraries alongside binary
  for lib in "$PERRY_INSTALL_TMP"/libperry_*.a "$PERRY_INSTALL_TMP"/libperry_*.a.gc-effects; do
    [ -f "$lib" ] && cp "$lib" "$LIB_DIR/"
  done
else
  echo "Installing to $INSTALL_DIR (requires sudo)..."
  sudo cp "$PERRY_INSTALL_TMP/perry" "$INSTALL_DIR/perry"
  sudo chmod 755 "$INSTALL_DIR/perry"
  for lib in "$PERRY_INSTALL_TMP"/libperry_*.a "$PERRY_INSTALL_TMP"/libperry_*.a.gc-effects; do
    [ -f "$lib" ] && sudo cp "$lib" "$LIB_DIR/"
  done
fi

echo ""
echo "Perry $LATEST installed successfully!"
echo ""
echo "Quick start:"
echo "  echo 'console.log(\"hello\")' > hello.ts"
echo "  perry hello.ts -o hello && ./hello"
echo ""
echo "Run 'perry doctor' to verify your setup."
