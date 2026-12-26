#!/usr/bin/env bash
set -euo pipefail

# UnifyMem Peer Node Deployment Script
#
# Syncs Cargo.toml, Cargo.lock, and crates/ to a secondary Apple Silicon Mac over SSH,
# builds unifymem-gateway in release mode, configures it to bind strictly to the private
# interface you specify (Thunderbolt bridge, trusted LAN, or Tailscale; allow_lan = false),
# installs and loads ~/Library/LaunchAgents/com.unifymem.peer.plist, and verifies /health
# and /v1/unify/status from the primary Mac.
#
# Usage:
#   scripts/deploy-peer.sh --host <ssh-host> --bind-ip <private-ip> [--port 11435] [--remote-dir work/unifymem-peer]
#
# Environment variables (optional defaults for flags):
#   UNIFYMEM_PEER_HOST        SSH host alias or user@host
#   UNIFYMEM_PEER_BIND_IP     Private interface IP to bind on the peer Mac (never 0.0.0.0)
#   UNIFYMEM_PEER_PORT        Gateway port (default: 11435)
#   UNIFYMEM_PEER_REMOTE_DIR  Remote workspace path relative to $HOME (default: work/unifymem-peer)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

SSH_HOST="${UNIFYMEM_PEER_HOST:-}"
PEER_BIND_IP="${UNIFYMEM_PEER_BIND_IP:-}"
PEER_PORT="${UNIFYMEM_PEER_PORT:-11435}"
REMOTE_DIR_REL="${UNIFYMEM_PEER_REMOTE_DIR:-work/unifymem-peer}"
PLIST_LABEL="com.unifymem.peer"

usage() {
  cat <<'EOF'
Usage: scripts/deploy-peer.sh --host <ssh-host> --bind-ip <private-ip> [options]

Deploy UnifyMem gateway as a launch-at-login peer node on a second Mac.

Required:
  --host <ssh-host>        SSH host alias or user@host for the peer Mac
  --bind-ip <private-ip>   Private IP to bind on the peer (Thunderbolt, LAN, or Tailscale)

Options:
  --port <port>            Gateway port on the peer (default: 11435)
  --remote-dir <rel-path>  Build directory relative to peer $HOME (default: work/unifymem-peer)
  -h, --help               Show this help message and exit

Example:
  scripts/deploy-peer.sh --host peer-mac --bind-ip 10.0.0.2
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --host)
      [[ $# -ge 2 ]] || { echo "ERROR: --host requires an argument" >&2; exit 2; }
      SSH_HOST="$2"
      shift 2
      ;;
    --bind-ip)
      [[ $# -ge 2 ]] || { echo "ERROR: --bind-ip requires an argument" >&2; exit 2; }
      PEER_BIND_IP="$2"
      shift 2
      ;;
    --port)
      [[ $# -ge 2 ]] || { echo "ERROR: --port requires an argument" >&2; exit 2; }
      PEER_PORT="$2"
      shift 2
      ;;
    --remote-dir)
      [[ $# -ge 2 ]] || { echo "ERROR: --remote-dir requires an argument" >&2; exit 2; }
      REMOTE_DIR_REL="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "ERROR: Unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -z "${SSH_HOST}" || -z "${PEER_BIND_IP}" ]]; then
  echo "ERROR: Both --host and --bind-ip are required." >&2
  usage >&2
  exit 2
fi

if [[ "${PEER_BIND_IP}" == "0.0.0.0" || "${PEER_BIND_IP}" == "::" ]]; then
  echo "ERROR: Refusing to bind peer gateway to wildcard address (${PEER_BIND_IP}). Use a private IP (Thunderbolt, LAN, or Tailscale)." >&2
  exit 1
fi

if [[ ! -f "${PROJECT_ROOT}/Cargo.toml" || ! -d "${PROJECT_ROOT}/crates" ]]; then
  echo "ERROR: Expected UnifyMem workspace at ${PROJECT_ROOT}" >&2
  exit 1
fi

echo "==> Checking SSH connectivity to ${SSH_HOST}..."
REMOTE_HOME="$(ssh -o ConnectTimeout=5 "${SSH_HOST}" 'printf "%s" "$HOME"')"
REMOTE_DIR="${REMOTE_HOME}/${REMOTE_DIR_REL}"
REMOTE_CFG_DIR="${REMOTE_HOME}/Library/Application Support/unifymem"
REMOTE_CFG_PATH="${REMOTE_CFG_DIR}/config.toml"
REMOTE_PLIST_DIR="${REMOTE_HOME}/Library/LaunchAgents"
REMOTE_PLIST_PATH="${REMOTE_PLIST_DIR}/${PLIST_LABEL}.plist"
REMOTE_BIN="${REMOTE_DIR}/target/release/unifymem-gateway"
REMOTE_LOG="${REMOTE_DIR}/peer.log"

echo "==> Creating remote workspace ${SSH_HOST}:${REMOTE_DIR}..."
ssh "${SSH_HOST}" "mkdir -p '${REMOTE_DIR}/crates' '${REMOTE_CFG_DIR}' '${REMOTE_PLIST_DIR}'"

echo "==> Syncing Cargo.toml, Cargo.lock, and crates/ (excluding target) to ${SSH_HOST}:${REMOTE_DIR}..."
rsync -az --delete \
  --exclude 'target/' \
  --exclude '.DS_Store' \
  "${PROJECT_ROOT}/crates/" \
  "${SSH_HOST}:${REMOTE_DIR}/crates/"

SYNC_ROOT_FILES=("${PROJECT_ROOT}/Cargo.toml")
if [[ -f "${PROJECT_ROOT}/Cargo.lock" ]]; then
  SYNC_ROOT_FILES+=("${PROJECT_ROOT}/Cargo.lock")
fi
rsync -az "${SYNC_ROOT_FILES[@]}" "${SSH_HOST}:${REMOTE_DIR}/"

echo "==> Building unifymem-gateway (--release) on ${SSH_HOST}..."
ssh "${SSH_HOST}" "export PATH=\"/opt/homebrew/bin:\$HOME/.cargo/bin:\$PATH\"
export CARGO_HOME=\"${REMOTE_HOME}/work/.cargo-home\"
mkdir -p \"\$CARGO_HOME\"
cd '${REMOTE_DIR}' && cargo build --release -p unifymem-gateway"

echo "==> Writing private-interface config to ${SSH_HOST}:${REMOTE_CFG_PATH}..."
ssh "${SSH_HOST}" "cat > '${REMOTE_CFG_PATH}'" <<EOF
# Managed by scripts/deploy-peer.sh
gateway_host = "${PEER_BIND_IP}"
gateway_port = ${PEER_PORT}
allow_lan = false
reserve_os_gb = 12.0
ignored_ports = [8000]
peers = []
EOF

echo "==> Installing LaunchAgent ${SSH_HOST}:${REMOTE_PLIST_PATH}..."
ssh "${SSH_HOST}" "cat > '${REMOTE_PLIST_PATH}'" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>${PLIST_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>${REMOTE_BIN}</string>
    </array>
    <key>WorkingDirectory</key>
    <string>${REMOTE_DIR}</string>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
        <key>RUST_LOG</key>
        <string>unifymem_gateway=info,tower_http=info</string>
    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>${REMOTE_LOG}</string>
    <key>StandardErrorPath</key>
    <string>${REMOTE_LOG}</string>
</dict>
</plist>
EOF

echo "==> Loading LaunchAgent ${PLIST_LABEL} on ${SSH_HOST}..."
ssh "${SSH_HOST}" "plutil -lint '${REMOTE_PLIST_PATH}' >/dev/null
UID_NUM=\$(id -u)
launchctl bootout gui/\${UID_NUM}/${PLIST_LABEL} 2>/dev/null || true
launchctl unload '${REMOTE_PLIST_PATH}' 2>/dev/null || true
sleep 1
launchctl bootstrap gui/\${UID_NUM} '${REMOTE_PLIST_PATH}' 2>/dev/null || launchctl load -w '${REMOTE_PLIST_PATH}'
launchctl kickstart -k gui/\${UID_NUM}/${PLIST_LABEL} 2>/dev/null || true"

echo "==> Verifying ${PEER_BIND_IP}:${PEER_PORT} from primary Mac..."
PEER_URL="http://${PEER_BIND_IP}:${PEER_PORT}"
READY=0
for _ in $(seq 1 20); do
  if curl -sf --max-time 3 "${PEER_URL}/health" >/dev/null 2>&1; then
    READY=1
    break
  fi
  sleep 1
done

if [[ "${READY}" -ne 1 ]]; then
  echo "ERROR: ${PEER_URL}/health did not respond within 20s. Recent peer.log:" >&2
  ssh "${SSH_HOST}" "tail -n 40 '${REMOTE_LOG}'" 2>/dev/null || true
  FW_STATE="$(ssh "${SSH_HOST}" '/usr/libexec/ApplicationFirewall/socketfilterfw --getglobalstate 2>/dev/null || true')"
  if echo "${FW_STATE}" | grep -q "State = 1"; then
    cat >&2 <<EOF

HINT: macOS Application Firewall is enabled on ${SSH_HOST} and may be blocking incoming
connections to the ad-hoc signed binary ${REMOTE_BIN}.
Approve it in System Settings -> Network -> Firewall on ${SSH_HOST}, or run:
  ssh -t ${SSH_HOST} 'sudo /usr/libexec/ApplicationFirewall/socketfilterfw --add ${REMOTE_BIN} --unblockapp ${REMOTE_BIN}'
EOF
  fi
  exit 1
fi

echo "--- GET ${PEER_URL}/health ---"
curl -sf --max-time 5 "${PEER_URL}/health"
echo ""
echo "--- GET ${PEER_URL}/v1/unify/status ---"
curl -sf --max-time 5 "${PEER_URL}/v1/unify/status" | python3 -c '
import sys, json
d = json.load(sys.stdin)
mem = d.get("memory") or {}
total_gb = mem.get("total_bytes", 0) / (1024**3)
used_gb = mem.get("used_bytes", 0) / (1024**3)
free_gb = mem.get("free_bytes", 0) / (1024**3)
print(json.dumps({
    "total_gb": round(total_gb, 2),
    "used_gb": round(used_gb, 2),
    "free_gb": round(free_gb, 2),
    "pressure_level": mem.get("pressure_level"),
    "engine_count": len(d.get("engines", [])),
    "loaded_model_count": len([m for m in d.get("models", []) if m.get("state") in ("loaded", "loading")]),
}, indent=2))
'
echo "==> Peer node deployed and verified at ${PEER_URL}!"
