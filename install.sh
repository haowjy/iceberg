#!/bin/sh
# Install the native `ikb` (and `iceberg`) binaries from GitHub Releases.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh
#
# Environment variables:
#   IKB_VERSION      Tag to install (e.g. v0.7.0). Default: latest release.
#   IKB_INSTALL_DIR  Destination directory. Default: $HOME/.local/bin.
#   IKB_BASE_URL     Override release download base URL (for mirrors or testing).

set -eu

REPO="haowjy/iceberg"
INSTALL_DIR="${IKB_INSTALL_DIR:-${HOME}/.local/bin}"

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Linux)  os_name="linux" ;;
    Darwin) os_name="macos" ;;
    *)
      echo "error: unsupported OS '$os'. On Windows, download ikb-windows-x64.zip from GitHub Releases or run: uv tool install meridian-iceberg" >&2
      exit 1
      ;;
  esac

  case "$arch" in
    x86_64|amd64)   arch_name="x64" ;;
    arm64|aarch64)  arch_name="arm64" ;;
    *)
      echo "error: unsupported architecture '$arch'. Build from source with: cargo install meridian-iceberg-cli" >&2
      exit 1
      ;;
  esac

  printf '%s-%s' "$os_name" "$arch_name"
}

main() {
  if ! command -v curl >/dev/null 2>&1; then
    echo "error: curl is required" >&2
    exit 1
  fi
  if ! command -v tar >/dev/null 2>&1; then
    echo "error: tar is required" >&2
    exit 1
  fi

  target="$(detect_target)"
  archive="ikb-${target}.tar.gz"

  if [ -n "${IKB_BASE_URL:-}" ]; then
    url="${IKB_BASE_URL%/}/${archive}"
  elif [ -n "${IKB_VERSION:-}" ]; then
    url="https://github.com/${REPO}/releases/download/${IKB_VERSION}/${archive}"
  else
    url="https://github.com/${REPO}/releases/latest/download/${archive}"
  fi

  tmp_dir="$(mktemp -d)"
  trap 'rm -rf "$tmp_dir"' EXIT INT TERM

  echo "Downloading ${url}..."
  curl -fsSL "$url" -o "${tmp_dir}/${archive}"

  tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
  if [ ! -f "${tmp_dir}/ikb" ] || [ ! -f "${tmp_dir}/iceberg" ]; then
    echo "error: archive ${archive} did not contain ikb and iceberg binaries" >&2
    exit 1
  fi

  mkdir -p "$INSTALL_DIR"
  chmod +x "${tmp_dir}/ikb" "${tmp_dir}/iceberg"
  mv -f "${tmp_dir}/ikb" "${INSTALL_DIR}/ikb"
  mv -f "${tmp_dir}/iceberg" "${INSTALL_DIR}/iceberg"

  echo "Installed ikb and iceberg to ${INSTALL_DIR}"
  case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
      echo ""
      echo "Add ${INSTALL_DIR} to your PATH:"
      echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
      ;;
  esac
}

main "$@"
