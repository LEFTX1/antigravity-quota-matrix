#!/usr/bin/env bash
# Antigravity Quota Monitor (quota-matrix) — macOS / Linux Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/scripts/install.sh | bash

set -euo pipefail

REPO_SLUG="LEFTX1/antigravity-quota-matrix"
ZIP_URL="https://github.com/${REPO_SLUG}/archive/refs/heads/main.zip"
TAR_URL="https://github.com/${REPO_SLUG}/archive/refs/heads/main.tar.gz"
TARGET_DIR="${HOME}/.gemini/config/plugins/quota-matrix"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "==> Installing Antigravity Quota Monitor (quota-matrix)..."

if command -v curl >/dev/null 2>&1 && command -v tar >/dev/null 2>&1; then
  echo "    Downloading latest main tarball..."
  curl -fsSL "${TAR_URL}" -o "${TMP_DIR}/repo.tar.gz"
  tar -xzf "${TMP_DIR}/repo.tar.gz" -C "${TMP_DIR}"
elif command -v curl >/dev/null 2>&1 && command -v unzip >/dev/null 2>&1; then
  echo "    Downloading latest main zip..."
  curl -fsSL "${ZIP_URL}" -o "${TMP_DIR}/repo.zip"
  unzip -q "${TMP_DIR}/repo.zip" -d "${TMP_DIR}"
else
  echo "Error: curl + (tar or unzip) are required." >&2
  exit 1
fi

SRC_DIR="$(find "${TMP_DIR}" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
if [ -z "${SRC_DIR}" ] || [ ! -f "${SRC_DIR}/plugin.json" ]; then
  echo "Error: plugin.json not found in downloaded package." >&2
  exit 1
fi

mkdir -p "${TARGET_DIR}"

for f in plugin.json README.md LICENSE mcp_config.json hooks.json; do
  if [ -f "${SRC_DIR}/${f}" ]; then
    cp -f "${SRC_DIR}/${f}" "${TARGET_DIR}/${f}"
  fi
done

for d in bin docs rust scripts skills ui; do
  if [ -d "${SRC_DIR}/${d}" ]; then
    rm -rf "${TARGET_DIR:?}/${d}"
    cp -R "${SRC_DIR}/${d}" "${TARGET_DIR}/${d}"
  fi
done

echo "    Installed plugin files to: ${TARGET_DIR}"

if [ ! -x "${TARGET_DIR}/bin/quota-matrix" ] && command -v cargo >/dev/null 2>&1; then
  echo "    Building native binary via cargo build --release ..."
  (cd "${TARGET_DIR}" && cargo build --release --manifest-path rust/Cargo.toml && mkdir -p bin && cp -f rust/target/release/quota-matrix bin/quota-matrix)
fi

REFRESHED=0
if [ -n "${ANTIGRAVITY_LS_ADDRESS:-}" ] && [ -n "${ANTIGRAVITY_CSRF_TOKEN:-}" ] && command -v curl >/dev/null 2>&1; then
  LS_ADDR="${ANTIGRAVITY_LS_ADDRESS/localhost:/127.0.0.1:}"
  if curl -sf --max-time 3 -H "Content-Type: application/json" -H "x-codeium-csrf-token: ${ANTIGRAVITY_CSRF_TOKEN}" -d '{"serverName":"quota-matrix_tracker"}' "http://${LS_ADDR}/exa.language_server_pb.LanguageServerService/RefreshMcpServers" >/dev/null 2>&1; then
    REFRESHED=1
    echo "    Triggered Antigravity MCP hot-reload (quota-matrix_tracker)."
  fi
fi

echo ""
echo "Done! Next steps / 下一步："
if [ "${REFRESHED}" -eq 1 ]; then
  echo "  1. MCP server reloaded automatically; reopen '额度监控' panel if it is currently open."
else
  echo "  1. Restart Antigravity (or toggle the plugin in Customizations > Installed)."
fi
echo "  2. Ask Antigravity: '打开额度监控面板' or open '额度监控' from the sidebar."
echo "  3. Existing local quota state & token cache (if any) were preserved."
