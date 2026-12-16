---
name: qwen4-local-ngrok
description: Launch the local Qwen4-35B-A3B model (llama.cpp ROCm on RX 9060 XT) and expose it via ngrok, then print the Cursor connection settings (base URL, API key, model name). Use when the user asks to start/use Qwen locally, publish it with ngrok, select Qwen in Cursor, or asks for the Cursor URL/API key/model name.
---

# Qwen4 ローカル起動・ngrok公開・Cursor接続

Qwen4-35B-A3B をローカルで起動し ngrok で公開して、Cursor で選択できる状態にする。

## 前提

- 対象マシン: RX 9060 XT 16GB（gfx1200）。Vulkanデバイスが列挙できない環境では ROCm版（Lemonadeプリビルド）を使う。判定は [`references/troubleshooting.md`](references/troubleshooting.md)
- 起動一式: `~/llama-qwen4/`（`run-qwen4.sh` / `start-all.sh` / `stop-all.sh` / `api-key.txt` / `public-base-url.txt`）
- モデル: `UD-IQ4_XS`、別名 `qwen4-35b-a3b`、認証は `--api-key-file ~/llama-qwen4/api-key.txt`

## 手順

1. 出力スクリプトを実行する。

```bash
.cursor/skills/qwen4-local-ngrok/scripts/report.sh
```

   - llama-server（127.0.0.1:8080）と ngrok tunnel が未起動なら `~/llama-qwen4/start-all.sh` で起動する。
   - 設定するURL、設定の開き方と設定先、選択するモデル、api-key の cat 結果、認証確認結果を出力する。

2. 出力をそのままユーザーに提示する。Cursor側の操作詳細は [`references/cursor-settings.md`](references/cursor-settings.md) を参照する。

3. 停止する場合は `~/llama-qwen4/stop-all.sh` を実行する。

## 設定値の所在

| 項目 | 値の取得元 |
|---|---|
| Base URL（Override OpenAI Base URL） | `~/llama-qwen4/public-base-url.txt`（ngrok再起動ごとに変わる） |
| OpenAI API Key | `cat ~/llama-qwen4/api-key.txt` |
| 選択するモデル（Add Custom Model） | `qwen4-35b-a3b` |

## 参照

- Cursorでの設定の開き方・設定先・選択方法: [`references/cursor-settings.md`](references/cursor-settings.md)
- 起動失敗・VRAM不足・URL変更時の対処: [`references/troubleshooting.md`](references/troubleshooting.md)
