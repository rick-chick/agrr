# トラブル対処

## 起動・公開の確認

```bash
curl -s http://127.0.0.1:8080/health        # llama-server: {"status":"ok"}
curl -s http://127.0.0.1:4040/api/tunnels   # ngrok: public_url があること
cat ~/llama-qwen4/public-base-url.txt       # Cursor設定用のBase URL
tail -20 ~/llama-qwen4/server.log           # llama-serverのログ
tail -20 ~/llama-qwen4/ngrok.log            # ngrokのログ
```

## 公開URLが変わる

ngrok無料ドメインは tunnel の起動ごとに変わる。`~/llama-qwen4/start-all.sh` を実行し直し、新しいBase URLをCursorの Override OpenAI Base URL に貼り直す。

## ngrokが起動しない

- 認証を確認する: `~/snap/ngrok/459/.config/ngrok/ngrok.yml` に `authtoken` があること（値は出力しない）。
- `ngrok config check` が Valid を返すこと、`~/llama-qwen4/ngrok.log` のエラーを読むこと。

## llama-serverが起動しない

- ポート競合を確認する: `ss -ltn | grep -E ':8080|:4040'`。
- `~/llama-qwen4/server.log` を読む。VRAM不足でOOMする場合は `~/llama-qwen4/run-qwen4.sh` の `--n-cpu-moe` を増やす（例: 20 → 22）。空きVRAMは `cat /sys/class/drm/card1/device/mem_info_vram_used` で見る。
- 未認証アクセスが401になること、認証付きでモデル一覧が返ることを確認する:

```bash
BASE=$(cat ~/llama-qwen4/public-base-url.txt)
KEY=$(cat ~/llama-qwen4/api-key.txt)
curl -s -o /dev/null -w '%{http_code}\n' "$BASE/models"                                                    # 401
curl -s "$BASE/models" -H "Authorization: Bearer $KEY"                                                     # qwen4-35b-a3b を含む
```

## Vulkanデバイスが列挙されない

- `vulkaninfo --summary` で `failed to query GPU info` が出る環境ではRADVがGPUを初期化できない。その環境ではROCm版（`~/llama-qwen4/rocm/` のLemonadeプリビルド、gfx120X）を使う。
- ドライバ更新後は `vulkaninfo` と `llama-cli --list-devices` で再確認してからVulkan版に切り替える。Vulkan版プリビルド（`llama-b<build>-bin-ubuntu-vulkan-x64.tar.gz`）はllama.cpp公式リリースから取得する。

## 生成が遅い

- 起動直後の初回リクエストはキャッシュ暖機で遅くなる。数分使ってから速度を判断する。
- 定常速度の目安は生成40〜60 tok/s。最適化する場合は `~/llama-qwen4/run-qwen4.sh` の `--n-cpu-moe` と `--moe-cache-mib` を調整し、空きVRAMを0.5GB以上残す。
