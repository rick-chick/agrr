#!/bin/bash
# Qwen4を起動・ngrok公開し、Cursor設定に必要な値を出力する。
set -u
DIR=$HOME/llama-qwen4
MODEL_NAME=qwen4-35b-a3b

health_ok() { curl -s -m 3 http://127.0.0.1:8080/health 2>/dev/null | grep -q '"ok"'; }
tunnel_url() {
  curl -s -m 3 http://127.0.0.1:4040/api/tunnels 2>/dev/null \
    | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['tunnels'][0]['public_url'])" 2>/dev/null
}

if ! health_ok || [ -z "$(tunnel_url)" ]; then
  "$DIR/start-all.sh" >/dev/null 2>&1 || true
fi
health_ok || { echo "ERROR: llama-server not healthy. See $DIR/server.log" >&2; exit 1; }

PUBLIC_URL=$(tunnel_url)
[ -n "${PUBLIC_URL:-}" ] || { echo "ERROR: ngrok tunnel not found. See $DIR/ngrok.log" >&2; exit 1; }
printf '%s/v1' "$PUBLIC_URL" > "$DIR/public-base-url.txt"
BASE_URL=$(cat "$DIR/public-base-url.txt")
API_KEY=$(cat "$DIR/api-key.txt")

UNAUTH_CODE=$(curl -s -o /dev/null -m 15 -w '%{http_code}' "$BASE_URL/models")
ALIAS_OK=$(curl -s -m 15 "$BASE_URL/models" -H "Authorization: Bearer $API_KEY" | grep -c "\"$MODEL_NAME\"")

cat <<EOF
=== Cursorに設定する値 ===
Base URL (Override OpenAI Base URL): $BASE_URL
OpenAI API Key: $API_KEY
選択するモデル (Add Custom Model): $MODEL_NAME

=== 設定の開き方・設定先 ===
1. Cursor Settings を開く (Ctrl+,、macOSは Cmd+,)
2. Models -> API Keys を開く
3. OpenAI API Key を有効化し、上記API Keyを貼る
4. Override OpenAI Base URL を有効化し、上記Base URLを貼る (末尾に / を付けない)
5. Add Custom Model で「$MODEL_NAME」を追加する
6. Chat/Agentのモデルピッカーで「$MODEL_NAME」を選択する

=== 確認結果 ===
llama-server health: ok (http://127.0.0.1:8080/health)
未認証GET /v1/models: HTTP $UNAUTH_CODE (401が正常)
認証付きGET /v1/models のモデル別名「$MODEL_NAME」: ${ALIAS_OK}件 (1が正常)
EOF
