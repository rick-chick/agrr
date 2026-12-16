# Cursorでの設定（開き方・設定先・モデル選択）

## 設定の開き方

1. Cursor Settings を開く（`Ctrl+,`、macOSは `Cmd+,`）。
2. **Models** を開く。
3. **API Keys** セクションで設定する。

## 設定先と値

| 設定先 | 値 |
|---|---|
| OpenAI API Key（有効化してキーを貼る） | `scripts/report.sh` の出力「OpenAI API Key」（`cat ~/llama-qwen4/api-key.txt` の結果） |
| Override OpenAI Base URL（有効化してURLを貼る） | `scripts/report.sh` の出力「Base URL」（`https://<ngrokドメイン>/v1`） |
| Add Custom Model | `qwen4-35b-a3b` |

- Base URLは `/v1` までを書き、末尾に `/` を付けない。`/v1/chat/completions` まで書かない（Cursorがパスを付ける）。
- モデル名はサーバー側の別名 `qwen4-35b-a3b` を一字一句正確に入力する。Cursorはエンドポイントのモデル一覧を取得しない。
- Verifyが通ったら、Chat/Agentのモデルピッカーで `qwen4-35b-a3b` を選択してテスト送信する。

## 注意

- Override OpenAI Base URL の有効中はCursor内蔵のGPT系モデルも同じエンドポイントへ向く。CursorのGPTモデルを使うときは上書きを無効に戻す。
- 対象はローカルChat/Agentのみ。Tab補完、Auto、Cloud Agentには適用されない。
- ngrokの無料ドメインは tunnel 再起動ごとに変わる。`~/llama-qwen4/start-all.sh` を再実行し、新しいBase URLをCursor側に貼り直す。
