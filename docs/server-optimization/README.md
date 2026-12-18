# サーバー最適化 課題一覧

`agrr-server`（および `agrr-adapters-sqlite` / `agrr-adapters-gcs` / `agrr-adapters-agrr`）のコード調査で特定したサーバー最適化課題を個別に文書化したもの。各課題の着手・実装状況は各文書の「状態」欄を参照すること（`02`, `04` は実装完了済み）。

各文書の「確認済み事実」はすべて実コード読解による静的確認（`file:line` 付き）であり、本番プロファイリングやベンチマークで未実測の項目は「未確認」と明記している。

| 文書 | 元項目 | 影響度 | 要点 |
|---|---|---|---|
| [01-sqlite-pool-and-pragmas](01-sqlite-pool-and-pragmas.md) | #1 | 大 | `SqlitePool` が毎クエリ `Connection::open()` / close を実行。`synchronous = NORMAL` 等の接続単位 PRAGMA が未適用（`litestream-rpo-rto-runbook.md` 方針と乖離） |
| [02-gcs-token-and-weather-cache](02-gcs-token-and-weather-cache.md) | #2 | 大 | GCS I/O ごとにメタデータサーバーへトークン取得。年次天気 JSON の直列取得・無キャッシュ・upsert 直後の再読込、`WeatherDataGatewayBundle` の毎リクエスト再生成 |
| [03-async-blocking-offload](03-async-blocking-offload.md) | #3 | 大 | HTTP ワーカー上の同期 SQLite / GCS / daemon / 起動バックフィルを `spawn_blocking` へ分離。実装済み |
| [04-http-compression-runtime-and-daemon](04-http-compression-runtime-and-daemon.md) | #5 | 中 | HTTP レスポンス圧縮未導入、`[profile.release]` 未設定、1 プロセス内に multi-thread Tokio Runtime が 4 つ、`AgrrDaemonClient` の 1 リクエスト 3 回ソケット接続 |
| [05-auth-query-and-memory-hygiene](05-auth-query-and-memory-hygiene.md) | #6 | 低〜中 | API キー検索が `api_key_hash` のユニークインデックスを使わず `api_key_prefix` でスキャン、Masters API の二重認証、掃除されないインメモリ `HashMap` 群 |

※ 本一覧はユーザー指定の元項目 **1, 2, 3, 5, 6** を対象とする（元項目 4: コールドスタート・Docker ベースイメージ・未使用キャッシュ DB 整理は対象外）。

---

## 推奨着手順

1. **01（SQLite 接続プール化＋接続単位 PRAGMA）** — すべての API・ジョブに広く効き、03（ブロッキング分離）や 05（認証クエリ最適化）の基盤にもなる。
2. **02（GCS トークンキャッシュ＋天気キャッシュ・並列取得）** — 気象・チャート・最適化の外部 I/O レイテンシを直接削減する。
3. **04（HTTP 圧縮・`[profile.release]`・ランタイム統合・daemon 接続削減）** — 変更の独立性が高く副作用が小さい。特に圧縮とリリースプロファイルは低リスクで即効性がある。
4. **05（API キー検索・Masters 二重認証・インメモリ Map 整理）** — 変更範囲が小さく独立して着手可能。01 と組み合わせると認証オーバーヘッドが最小化される。
5. **03（非同期ワーカーからのブロッキング分離）** — 実装済み。HTTP ランタイムの同期処理は `spawn_blocking`（上限 16）。ジョブランタイムの HTTP への統合は含まない。詳細は [03](03-async-blocking-offload.md)。

---

## 共通の制約・運用前提

- **本番環境**: Cloud Run `agrr-production`（`--cpu 2`, `--memory 2Gi`, `--max-instances 1`, `--min-instances 0`、`--timeout 600`）。根拠: `.cursor/skills/deploy-server/scripts/_agrr-server-cloud-run.sh:136-147`。
- **Litestream 整合性**: 単一インスタンス・単一 writer 構成（`config/litestream.yml`, `docs/ops/litestream-rpo-rto-runbook.md`）。SQLite の書き込み直列化と `WAL + synchronous = NORMAL` 方針を維持すること。
- **アーキテクチャ規約**: `ARCHITECTURE.md` / `docs/architecture/LAYER-RULES.md` に従い、最適化はアダプタ・エッジ層（`agrr-adapters-*`, `agrr-server`）に閉じ込め、`crates/agrr-domain` にインフラ詳細を持ち込まない。
- **テスト実行**: `test-common` スクリプトのみを使用（`run-test-rust-domain.sh`, `scripts/run-rust-contract-tests.sh`, `run-test-frontend.sh`）。`crates/*` 変更後の Docker 検証前は `.cursor/skills/dev-docker/scripts/rebuild-restart.sh` が必須。
