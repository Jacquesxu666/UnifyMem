#!/usr/bin/env bash
set -euo pipefail

# UnifyMem v0.5 Smoke Test Script
#
# Usage:
#   scripts/smoke.sh                  # Read-only gateway self-check (safe, no model loading)
#   scripts/smoke.sh --live           # Opt-in live invocation tests (text, embed, STT, TTS, image)
#   scripts/smoke.sh --live --video   # Live tests + short video generation job
#
# Environment variables:
#   UNIFYMEM_GATEWAY_URL   Default: http://127.0.0.1:11435
#   UNIFYMEM_API_KEY       Optional Bearer token if gateway auth is enabled
#   SMOKE_TEXT_MODEL       Default: fast
#   SMOKE_EMBED_MODEL      Default: embed
#   SMOKE_STT_MODEL        Default: stt
#   SMOKE_TTS_MODEL        Default: tts
#   SMOKE_IMAGE_MODEL      Default: image
#   SMOKE_VIDEO_MODEL      Default: video

GATEWAY_URL="${UNIFYMEM_GATEWAY_URL:-http://127.0.0.1:11435}"
GATEWAY_URL="${GATEWAY_URL%/}"
API_KEY="${UNIFYMEM_API_KEY:-}"

LIVE_MODE=0
VIDEO_MODE=0

usage() {
  cat <<'EOF'
Usage: scripts/smoke.sh [--live] [--video] [--url URL] [--help]

Modes:
  (default)        Read-only gateway self-check (/health, /v1/models,
                   /v1/unify/status, /v1/unify/aliases, /v1/unify/metrics,
                   /v1/unify/cluster, /v1/unify/assets, /v1/unify/workers,
                   /v1/unify/memory/status, /v1/unify/memory/brief, POST /mcp).
                   Does NOT load or unload any models.
  --live           Opt-in live invocation test: text chat, embedding, STT
                   (macOS say + afconvert), TTS, and low-step image generation.
                   WARNING: May load models into unified memory and evict idle models!
  --live --video   Additionally runs a short video generation job (heavy memory usage).
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --live)
      LIVE_MODE=1
      shift
      ;;
    --video)
      VIDEO_MODE=1
      shift
      ;;
    --url)
      if [[ $# -lt 2 ]]; then
        echo "ERROR: --url requires an argument" >&2
        exit 2
      fi
      GATEWAY_URL="${2%/}"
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

if [[ "$VIDEO_MODE" -eq 1 && "$LIVE_MODE" -eq 0 ]]; then
  echo "ERROR: --video requires --live" >&2
  exit 2
fi

AUTH_ARGS=()
if [[ -n "$API_KEY" ]]; then
  AUTH_ARGS=(-H "Authorization: Bearer ${API_KEY}")
fi

PASS_COUNT=0
FAIL_COUNT=0
TMP_DIR=""

cleanup() {
  if [[ -n "$TMP_DIR" && -d "$TMP_DIR" ]]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

log_step() {
  printf '\n==> %s\n' "$1"
}

pass() {
  PASS_COUNT=$((PASS_COUNT + 1))
  printf '  [PASS] %s\n' "$1"
}

fail() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  printf '  [FAIL] %s\n' "$1" >&2
}

check_get_json() {
  local name="$1"
  local path="$2"
  local body_file
  body_file="$(mktemp)"
  local http_code
  http_code="$(curl -sS --max-time 15 -o "$body_file" -w '%{http_code}' "${AUTH_ARGS[@]}" "${GATEWAY_URL}${path}" || echo "000")"
  if [[ "$http_code" -ge 200 && "$http_code" -lt 300 ]]; then
    local preview
    preview="$(head -c 200 "$body_file" | tr '\n' ' ')"
    pass "${name} (HTTP ${http_code}): ${preview}"
  else
    local err_preview
    err_preview="$(head -c 200 "$body_file" | tr '\n' ' ')"
    fail "${name} (HTTP ${http_code}): ${err_preview}"
  fi
  rm -f "$body_file"
}

check_post_json() {
  local name="$1"
  local path="$2"
  local payload="$3"
  local body_file
  body_file="$(mktemp)"
  local http_code
  http_code="$(curl -sS --max-time 15 -o "$body_file" -w '%{http_code}' \
    "${AUTH_ARGS[@]}" \
    -H "Content-Type: application/json" \
    -d "$payload" \
    "${GATEWAY_URL}${path}" || echo "000")"
  if [[ "$http_code" -ge 200 && "$http_code" -lt 300 ]]; then
    local preview
    preview="$(head -c 200 "$body_file" | tr '\n' ' ')"
    pass "${name} (HTTP ${http_code}): ${preview}"
  else
    local err_preview
    err_preview="$(head -c 200 "$body_file" | tr '\n' ' ')"
    fail "${name} (HTTP ${http_code}): ${err_preview}"
  fi
  rm -f "$body_file"
}

log_step "Read-only UnifyMem Gateway self-check (${GATEWAY_URL})"
check_get_json "GET /health" "/health"
check_get_json "GET /v1/models" "/v1/models"
check_get_json "GET /v1/unify/status" "/v1/unify/status"
check_get_json "GET /v1/unify/aliases" "/v1/unify/aliases"
check_get_json "GET /v1/unify/metrics" "/v1/unify/metrics"
check_get_json "GET /v1/unify/cluster" "/v1/unify/cluster"
check_get_json "GET /v1/unify/assets" "/v1/unify/assets"
check_get_json "GET /v1/unify/workers" "/v1/unify/workers"
check_get_json "GET /v1/unify/memory/status" "/v1/unify/memory/status"
check_get_json "GET /v1/unify/memory/brief" "/v1/unify/memory/brief"
check_post_json "POST /mcp (tools/list)" "/mcp" '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'

if [[ "$LIVE_MODE" -eq 0 ]]; then
  printf '\nRead-only self-check finished: %d passed, %d failed.\n' "$PASS_COUNT" "$FAIL_COUNT"
  printf 'Tip: Pass --live to run opt-in live model invocation checks.\n'
  [[ "$FAIL_COUNT" -eq 0 ]]
  exit $?
fi

cat <<'EOF'

========================================================================
WARNING: Running --live smoke tests against local inference engines!
  - This WILL invoke live models (text, embedding, STT, TTS, image).
  - Loading models consumes unified memory and may trigger eviction of
    currently resident idle models depending on your AutoEvictMode.
  - Press Ctrl-C within 3 seconds to abort.
========================================================================
EOF
if [[ "$VIDEO_MODE" -eq 1 ]]; then
  echo "WARNING: --video enabled — video generation (Wan2.2 TI2V 5B) uses heavy unified memory and takes several minutes!"
fi
sleep 3

TMP_DIR="$(mktemp -d -t unifymem-smoke.XXXXXX)"

TEXT_MODEL="${SMOKE_TEXT_MODEL:-fast}"
EMBED_MODEL="${SMOKE_EMBED_MODEL:-embed}"
STT_MODEL="${SMOKE_STT_MODEL:-stt}"
TTS_MODEL="${SMOKE_TTS_MODEL:-tts}"
IMAGE_MODEL="${SMOKE_IMAGE_MODEL:-image}"
VIDEO_MODEL="${SMOKE_VIDEO_MODEL:-video}"

log_step "Live 1/5: Text Chat (/v1/chat/completions, model=${TEXT_MODEL})"
CHAT_OUT="${TMP_DIR}/chat.json"
CHAT_CODE="$(curl -sS --max-time 180 -o "$CHAT_OUT" -w '%{http_code}' \
  "${AUTH_ARGS[@]}" \
  -H "Content-Type: application/json" \
  -d "{\"model\":\"${TEXT_MODEL}\",\"messages\":[{\"role\":\"user\",\"content\":\"Reply with exactly: OK\"}],\"max_tokens\":16,\"stream\":false}" \
  "${GATEWAY_URL}/v1/chat/completions" || echo "000")"
if [[ "$CHAT_CODE" -ge 200 && "$CHAT_CODE" -lt 300 ]]; then
  pass "Text chat (HTTP ${CHAT_CODE}): $(head -c 160 "$CHAT_OUT" | tr '\n' ' ')"
else
  fail "Text chat (HTTP ${CHAT_CODE}): $(head -c 200 "$CHAT_OUT" | tr '\n' ' ')"
fi

log_step "Live 2/5: Embeddings (/v1/embeddings, model=${EMBED_MODEL})"
EMBED_OUT="${TMP_DIR}/embed.json"
EMBED_CODE="$(curl -sS --max-time 120 -o "$EMBED_OUT" -w '%{http_code}' \
  "${AUTH_ARGS[@]}" \
  -H "Content-Type: application/json" \
  -d "{\"model\":\"${EMBED_MODEL}\",\"input\":\"UnifyMem unified memory router\"}" \
  "${GATEWAY_URL}/v1/embeddings" || echo "000")"
if [[ "$EMBED_CODE" -ge 200 && "$EMBED_CODE" -lt 300 ]]; then
  pass "Embeddings (HTTP ${EMBED_CODE}): $(head -c 160 "$EMBED_OUT" | tr '\n' ' ')"
else
  fail "Embeddings (HTTP ${EMBED_CODE}): $(head -c 200 "$EMBED_OUT" | tr '\n' ' ')"
fi

log_step "Live 3/5: Speech-to-Text (/v1/audio/transcriptions, model=${STT_MODEL})"
if command -v say >/dev/null 2>&1 && command -v afconvert >/dev/null 2>&1; then
  AIFF_FILE="${TMP_DIR}/sample.aiff"
  WAV_FILE="${TMP_DIR}/sample.wav"
  say -o "$AIFF_FILE" "Hello UnifyMem local speech test"
  afconvert -f WAVE -d LEI16@16000 -c 1 "$AIFF_FILE" "$WAV_FILE"
  STT_OUT="${TMP_DIR}/stt.json"
  STT_CODE="$(curl -sS --max-time 120 -o "$STT_OUT" -w '%{http_code}' \
    "${AUTH_ARGS[@]}" \
    -F "model=${STT_MODEL}" \
    -F "file=@${WAV_FILE};type=audio/wav" \
    "${GATEWAY_URL}/v1/audio/transcriptions" || echo "000")"
  if [[ "$STT_CODE" -ge 200 && "$STT_CODE" -lt 300 ]]; then
    pass "STT transcription (HTTP ${STT_CODE}): $(head -c 160 "$STT_OUT" | tr '\n' ' ')"
  else
    fail "STT transcription (HTTP ${STT_CODE}): $(head -c 200 "$STT_OUT" | tr '\n' ' ')"
  fi
else
  fail "STT test skipped: macOS 'say' or 'afconvert' not found"
fi

log_step "Live 4/5: Text-to-Speech (/v1/audio/speech, model=${TTS_MODEL})"
TTS_OUT="${TMP_DIR}/speech.audio"
TTS_CODE="$(curl -sS --max-time 120 -o "$TTS_OUT" -w '%{http_code}' \
  "${AUTH_ARGS[@]}" \
  -H "Content-Type: application/json" \
  -d "{\"model\":\"${TTS_MODEL}\",\"input\":\"UnifyMem audio check\",\"voice\":\"alloy\"}" \
  "${GATEWAY_URL}/v1/audio/speech" || echo "000")"
if [[ "$TTS_CODE" -ge 200 && "$TTS_CODE" -lt 300 && -s "$TTS_OUT" ]]; then
  TTS_BYTES="$(wc -c < "$TTS_OUT" | tr -d ' ')"
  pass "TTS synthesis (HTTP ${TTS_CODE}): received ${TTS_BYTES} bytes"
else
  fail "TTS synthesis (HTTP ${TTS_CODE}): $(head -c 200 "$TTS_OUT" | tr '\n' ' ')"
fi

log_step "Live 5/5: Low-step Image Generation (/v1/images/generations, model=${IMAGE_MODEL})"
IMG_OUT="${TMP_DIR}/image.json"
IMG_CODE="$(curl -sS --max-time 240 -o "$IMG_OUT" -w '%{http_code}' \
  "${AUTH_ARGS[@]}" \
  -H "Content-Type: application/json" \
  -d "{\"model\":\"${IMAGE_MODEL}\",\"prompt\":\"A minimalist ceramic mug on a wooden desk, soft daylight\",\"size\":\"512x512\",\"steps\":4,\"response_format\":\"url\"}" \
  "${GATEWAY_URL}/v1/images/generations" || echo "000")"
if [[ "$IMG_CODE" -ge 200 && "$IMG_CODE" -lt 300 ]]; then
  pass "Image generation (HTTP ${IMG_CODE}): $(head -c 180 "$IMG_OUT" | tr '\n' ' ')"
else
  fail "Image generation (HTTP ${IMG_CODE}): $(head -c 200 "$IMG_OUT" | tr '\n' ' ')"
fi

if [[ "$VIDEO_MODE" -eq 1 ]]; then
  log_step "Live Extra: Short Video Generation (/v1/videos, model=${VIDEO_MODEL})"
  VID_OUT="${TMP_DIR}/video_job.json"
  VID_CODE="$(curl -sS --max-time 60 -o "$VID_OUT" -w '%{http_code}' \
    "${AUTH_ARGS[@]}" \
    -H "Content-Type: application/json" \
    -d "{\"model\":\"${VIDEO_MODEL}\",\"prompt\":\"Gentle ocean waves at sunrise, calm cinematic shot\",\"width\":480,\"height\":320,\"frames\":17,\"fps\":16,\"steps\":6}" \
    "${GATEWAY_URL}/v1/videos" || echo "000")"
  if [[ "$VID_CODE" -ge 200 && "$VID_CODE" -lt 300 ]]; then
    JOB_ID="$(sed -n 's/.*"id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$VID_OUT" | head -n 1)"
    pass "Video job submitted (HTTP ${VID_CODE}, job_id=${JOB_ID:-unknown})"
    if [[ -n "$JOB_ID" ]]; then
      echo "  Polling /v1/unify/jobs/${JOB_ID} (up to 600s)..."
      DEADLINE=$(( $(date +%s) + 600 ))
      FINAL_STATE=""
      while [[ $(date +%s) -lt $DEADLINE ]]; do
        JOB_STATUS="$(curl -sS --max-time 15 "${AUTH_ARGS[@]}" "${GATEWAY_URL}/v1/unify/jobs/${JOB_ID}" || true)"
        if echo "$JOB_STATUS" | grep -qi '"succeeded"'; then
          FINAL_STATE="succeeded"
          break
        elif echo "$JOB_STATUS" | grep -qiE '"failed"|"cancelled"'; then
          FINAL_STATE="failed"
          break
        fi
        sleep 5
      done
      if [[ "$FINAL_STATE" == "succeeded" ]]; then
        pass "Video job ${JOB_ID} succeeded"
      else
        fail "Video job ${JOB_ID} ended with state=${FINAL_STATE:-timeout}"
      fi
    fi
  else
    fail "Video job submit (HTTP ${VID_CODE}): $(head -c 200 "$VID_OUT" | tr '\n' ' ')"
  fi
fi

printf '\nLive smoke test summary: %d passed, %d failed.\n' "$PASS_COUNT" "$FAIL_COUNT"
[[ "$FAIL_COUNT" -eq 0 ]]
