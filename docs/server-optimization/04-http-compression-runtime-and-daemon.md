# 04: HTTP 圧縮・リリース最適化・ランタイム統合・daemon 接続削減（元項目 #5）

- 状態: 実装完了（Step 1〜4 実施済み）
- 対象: `Cargo.toml`, `crates/agrr-server/Cargo.toml`, `crates/agrr-server/src/lib.rs`, `crates/agrr-server/src/jobs.rs`, `crates/agrr-adapters-agrr/src/daemon_client.rs`
- 影響度: **中（Medium）**

---

## 1. 概要

HTTP 転送効率・コンパイル最適化・プロセス内スレッド資源・Python daemon との IPC の 4 点に、比較的低リスクで改善できる余地が残っている。具体的には (a) HTTP レスポンス圧縮（gzip / br）の未導入、(b) ルート `Cargo.toml` の `[profile.release]` 未設定、(c) `JobChainDispatcher` がインスタンスごとに独立したマルチスレッド Tokio Runtime と永久 `pending()` スレッドを生成し 1 プロセス内に計 4 つのランタイムが立っている点、(d) `AgrrDaemonClient` が 1 リクエストで 3 回 Unix ソケット接続を行い、さらに Tokio 外からは毎回ランタイムを新規生成している点である。

---

## 2. 現状（確認済み事実）

| 項目 | 事実 | 根拠 |
|---|---|---|
| HTTP 圧縮なし | `tower-http`（`0.6.11`）の features は `["trace", "cors"]` のみで、`CompressionLayer`（`compression-gzip` / `compression-br`）が未導入。Router 構築は `run_http_server()` にインライン化されている | `crates/agrr-server/Cargo.toml:40`, `crates/agrr-server/src/lib.rs:137-194` |
| `[profile.release]` 未設定 | ワークスペースルート `Cargo.toml` に `[profile.release]` セクションが無い（`lto`, `codegen-units`, `strip` すべてデフォルト） | `Cargo.toml:1-24` |
| 4 つの multi-thread Tokio Runtime | `JobChainDispatcher::with_max_concurrent_chains` が毎回 `Builder::new_multi_thread().enable_all().build()` + `std::thread::spawn` で永久 `pending()` スレッドを生成。`AppState::from_env()` がこれを 3 インスタンス（weather / optimization / task_schedule_regen）生成するため、`#[tokio::main]` と合わせて計 4 つのマルチスレッドランタイムが常駐する。さらに `test_app_state()` が約 60 箇所から呼ばれテスト実行時に大量のランタイム・スレッドがリークしている | `crates/agrr-server/src/jobs.rs:36-53`, `crates/agrr-server/src/state.rs:106-110`, `crates/agrr-server/src/main.rs:3`, `crates/agrr-server/src/test_support.rs:271-275` |
| 非 Tokio CLI からの `AppState::from_env()` 呼び出し | `optimization-chain-run` バイナリは非 `#[tokio::main]` の同期 `fn main()` から `AppState::from_env()` を呼んでいる（メイン `Handle::current()` 必須化は不可） | `crates/agrr-server/src/bin/optimization_chain_run.rs:68,79` |
| `#[tokio::test]` 内での `AppState` drop | `cable.rs` の 4 つの `#[tokio::test]` が `AppState` を async コンテキスト内で drop している。永久スレッドを外して `Arc<Runtime>` を drop すると Tokio の blocking-drop パニックが起きる | `crates/agrr-server/src/cable.rs:1006,1044,1088,1124` |
| daemon の 1 リクエスト 3 回接続 | `execute_daemon_args_once` で `self.daemon_running()`（1 回目の `UnixStream::connect` → 即切断）を呼んだ後、`execute_json_command` 内で再度 `self.daemon_running()`（2 回目の接続→即切断）を呼び、その後に `UnixStream::connect`（3 回目）で本送信している | `crates/agrr-adapters-agrr/src/daemon_client.rs:85-115,135-145` |
| daemon 呼び出しごとの Runtime 生成 | `execute_daemon_args_once` は Tokio ランタイム外から呼ばれるたびに `tokio::runtime::Builder::new_current_thread().enable_all().build()` を生成・破棄し、ランタイム内からは `block_in_place`（`current_thread` ではパニック）を呼んでいる | `crates/agrr-adapters-agrr/src/daemon_client.rs:92-100` |
| 既存テストの 1 回 `accept()` 挙動 | `task_schedule_progress_gateway_test.rs` のフェイクソケットは 1 回しか `accept()` しておらず、現行の 3 回接続では空接続でリスナーが終了し偶然 `NotRunning` 経路で通っていた | `crates/agrr-adapters-agrr/tests/task_schedule_progress_gateway_test.rs:114-126` |
| R4 契約クライアントの圧縮ヘッダ | `crates/agrr-r4-contract` の `reqwest` は `["blocking", "json", "rustls-tls", "cookies"]`（`gzip`/`brotli` 無し）であり、デフォルトでは `Accept-Encoding` を送らない | `crates/agrr-r4-contract/Cargo.toml:12` |

**未確認事項**:
- 本番 GCP Cloud Load Balancing（Cloud CDN / LB）側で動的 API レスポンスを自動圧縮しているかどうかは未確認（ただし Cloud Run と LB 間、およびローカル Docker / 直アクセスでは確実に無圧縮）。
- `lib/core/agrr` の Python daemon 側が、ダミー接続→即切断（`daemon_running()`）を受けるたびに不要なエラーログや accept ハンドラ起動をしていないかは未確認。

---

## 3. 影響範囲とボトルネックの仕組み

1. **JSON 転送量**: `climate_data`・`temperature_chart`・ワークベンチ `/data`・`task_schedules` などの大きい JSON レスポンスは圧縮率が非常に高く（通常 70〜85% 削減）、モバイル回線や遠隔クライアントでのダウンロード時間が短縮される。
2. **バイナリサイズと実行効率**: `strip = "debuginfo"` + `lto = "thin"` により、Docker イメージサイズ・コンテナ起動時のページ読み込み量削減と、クロス・クレート（`agrr-server` ↔ `agrr-domain` ↔ `agrr-adapters-*`）のインライン化が効く。
3. **過剰スレッドのメモリ・スケジューリング負荷**: 2 vCPU 環境で 4 つのマルチスレッド Tokio Runtime がそれぞれワーカースレッド群・タイマー・I/O ドライバ・監視スレッドを抱えるため、スレッドスタックメモリと OS コンテキストスイッチが無駄に増えている。
4. **daemon IPC の無駄とノイズ**: 1 回のコマンド実行ごとに 2 回も空接続してすぐ切断しており、Python daemon 側で不要な `accept()` + EOF 処理が毎度発生する。さらに同期呼び出しごとに Tokio ランタイムを起動・破棄している。

---

## 4. 対応方針（確定設計）

`crates/agrr-domain` は一切変更せず、すべての最適化をアダプタ・エッジ層・ワークスペース設定に閉じる。4 つは互いに独立しているため、小さなステップに分けて TDD（RED → GREEN）で段階導入する。

### 4.1 `AgrrDaemonClient` の接続削減と同期 I/O 化（Step 1）

- `execute_daemon_args_once` および `execute_json_command` 冒頭の事前 `self.daemon_running()` 呼び出しを削除し、直接 `UnixStream::connect(&self.socket_path)` を試みる。
  - 現行 `daemon_running()` と 100% 同一のエラー契約（`daemon_unavailable.rs:36-38` の `is_daemon_not_running` および既存テスト）を維持するため、`connect()` の失敗はすべて `AgrrDaemonError::NotRunning(self.socket_path.display().to_string())` へマッピングする。
  - 接続成功後の `write_all` / `read_to_end` の失敗は従来通り `AgrrDaemonError::Io` とし、既存の `request_time_recoverable` でリトライする。
- 同期メソッド `execute_daemon_args_once` からは都度 `Builder::new_current_thread()` 生成を撤去し、標準ライブラリの同期 `std::os::unix::net::UnixStream` で直接 `write_all` + `write_all(b"\n")` + `read_to_end` を行う。
- **ワーカー枯渇防止（課題 03 完了までの保護）**: `execute_daemon_args` は `tokio::runtime::Handle::try_current()` が `RuntimeFlavor::MultiThread` の場合のみ `tokio::task::block_in_place` でリトライを含め全体を囲み、2 vCPU 環境で HTTP ワーカーが枯渇するのを防ぐ（Tokio 外・`CurrentThread` では直接実行しパニックしない）。
- 非同期メソッド `execute_json_command`（`pub async fn`）は公開 API 互換のため維持し、事前 `daemon_running()` を削って `tokio::net::UnixStream::connect` の失敗を `NotRunning` へマッピングする。
- `daemon_running()` 自体は `/api/v1/ready`・`daemon_wakeup.rs`・`backdoor/daemon_status.rs` で使用されているため公開 API として維持する。
- ソケットタイムアウトは、長時間最適化を誤って中断しないよう Step 1 では現行契約（無制限）を維持する。

### 4.2 HTTP レスポンス圧縮の導入と `/cable` 分離（Step 2）

- `crates/agrr-server/Cargo.toml` の `tower-http` に `"compression-gzip"`, `"compression-br"` を追加する。
- `crates/agrr-server/src/lib.rs` から Router 構築を `pub fn build_app(state: AppState) -> Router` として抽出する（`run_http_server()` は `build_app(state)` を呼ぶ構成）。
- **ルート分割による `/cable` 隔離**:
  - WebSocket Upgrade（`101 Switching Protocols`）への干渉を防ぐため、HTTP ルート群（`/health`, `/up`, 全 API / auth / masters / `work_record_photos` + fallback）にのみ `CompressionLayer` を適用し、その外側で `.merge(cable::routes())` する。
  - ミドルウェア順序（外 → 内）: `security_headers` → `CorsLayer` → `TraceLayer` →（HTTP ルートのみ `CompressionLayer`）／（`/cable` は非圧縮）→ ハンドラ。
- **CPU 負荷配慮（Cloud Run 2 vCPU）**:
  - `tower-http 0.6.11` の `CompressionLevel` 仕様を確認のうえ、Brotli デフォルト品質（level 11 相当）による CPU 圧迫を避けるため、`CompressionLevel::Fastest`（または動的 API 向け低レイテンシ品質）を明示設定する。
- 画像バイナリ（`work_record_photos` の `image/jpeg` 等）および 32 バイト未満の応答（`/up`, `/health`）は `DefaultPredicate` により非圧縮となることをテストで明示確認する。

### 4.3 `JobChainDispatcher` の Tokio Runtime 統合（Step 3）

- 課題 03（`spawn_blocking` 分離）が完了するまでは HTTP メインランタイムとジョブ処理の隔離（R2）が必要なため、**ジョブ専用ランタイムを 3 つ → 1 つに統合（プロセス全体で 4 → 2）**する。
- `crates/agrr-server/src/jobs.rs` にプロセス共有の単一ジョブランタイムを保持する `shared_job_runtime_handle() -> Handle`（`OnceLock<Runtime>`, `worker_threads >= 2`, `thread_name("agrr-job-worker")`）を導入する。
- 永久 `std::thread::spawn(move || rt.block_on(pending()))` スレッドおよび `_runtime` フィールドを撤去する（`OnceLock` がプロセス寿命で `Runtime` を保持するため監視スレッド不要かつ `#[tokio::test]` 内の async drop パニックも発生しない）。
- `JobChainDispatcher::with_handle(handle: Handle, max_concurrent_chains: Option<usize>) -> Self` を中核コンストラクタとし、`new()` / `with_max_concurrent_chains(...)` は内部で `shared_job_runtime_handle()` を使う。
  - これにより `AppState::from_env()`・`test_app_state()`・非 Tokio CLI（`optimization-chain-run`）の互換性を保ちつつ、将来の課題 03 完了後にメイン `Handle` を注入するだけで 2 → 1 統合も可能な構造にする。
- 既存の分離要件（weather / optimization / task_schedule_regen の独立キューおよび `DEFAULT_OPTIMIZATION_MAX_CONCURRENT_CHAINS = 5` の実効並列度）を 2 vCPU 環境でも維持するため、`jobs.rs` に `run_blocking_in_span` および `JobStep::blocking` / `JobStep::blocking_after_delay`（`tokio::task::spawn_blocking` + `tracing::Span` 伝播 + パニック時安全中断）を導入し、全 4 ジョブモジュール（`farm_weather_fetch`, `scheduler_weather_update`, `optimization_job_chain`/`optimization_chain_run`, `task_schedule_generation`）の同期処理をブロッキングスレッドプールへオフロードした。

### 4.4 `[profile.release]` の追加（Step 4）

- ルート `Cargo.toml` に以下を追加した（`panic = "unwind"` は Tokio/Axum タスク隔離維持のためデフォルトのまま維持、`codegen-units = 1` は不採用）：

```toml
[profile.release]
lto = "thin"
strip = "symbols"
```

- **実測による選定理由とトレードオフ**:
  - 初期候補の `strip = "debuginfo"` を実測したところ、Rust の release プロファイルは既定で `debug = false` のため削減効果が得られなかった（`agrr-server`: 30,463,744 B → 30,825,280 B、`agrr-migrate`: 12,750,168 B → 12,513,200 B）。
  - `strip = "symbols"` の実測ではビルド時間増なし（102s → 102s）で **`agrr-server`: 30,463,744 B → 24,596,944 B（-19.3%）**、**`agrr-migrate`: 12,750,168 B → 10,128,624 B（-20.6%）** を達成したため採用した。
  - **トレードオフ**: シンボルテーブル除去により、本番 Cloud Run でパニックが発生した際に `RUST_BACKTRACE=1` での関数名解決ができなくなる（`panic = "unwind"` のためパニックメッセージ・ファイル名・行番号および OTel/tracing スパンは維持される）。本番で詳細バックトレースが必要になった場合は `strip = "none"` へ戻すことで容易に復元できる。

### 4.5 実装・検証実績（実測サマリ）

- **Step 1（`AgrrDaemonClient`）**: `cargo test -p agrr-adapters-agrr` 全 45 件 GREEN（1 リクエスト 1 接続・stale socket `NotRunning`・`current_thread` / `multi_thread` 両 Tokio ランタイム内呼び出し・2 ワーカー上でのワーカー枯渇防止テスト・`task_schedule_progress_gateway_test` 含む）。
- **Step 2（HTTP 圧縮）**: `CompressionLayer::new().quality(CompressionLevel::Precise(4))`（Brotli quality 4 / Gzip level 4）を HTTP ルートにのみ適用し、`/cable` を分離。`http_compression_tests` 全 6 件 GREEN（gzip / br 展開一致＋`Vary: accept-encoding`・無指定非圧縮・`/up` `/health` 32B 未満非圧縮・`image/jpeg` 非圧縮・`Accept-Encoding: gzip, br` 付き `/cable` WS 接続）。
- **Step 3（`JobChainDispatcher` 統合＋同期ジョブのブロッキングオフロード）**: `OnceLock<Runtime>`（`agrr-job-worker`）共有ハンドル化＋永久 `pending()` スレッド撤去＋全 4 ジョブモジュールの `JobStep::blocking` / `run_blocking_in_span` 化。`jobs::tests` 全 11 件（2 ワーカー上での同期ブロッキング非阻害・5 並列実行・パニック隔離含む）、`agrr-server` 全 633 件 GREEN。
- **Step 4（`[profile.release]` + 全体回帰）**:
  - `.cursor/skills/test-common/scripts/run-test-rust-domain.sh`: GREEN（1,240 + 29 件）。
  - `Dockerfile.agrr-server` ビルド＆実コンテナ検証: 成功。本物 `agrr` daemon 稼働（`/api/v1/ready` 200）、`/api/v1/health` の `gzip` / `br` / 非圧縮応答、および `tokio-rt-worker` 1 組 + `agrr-job-worker` 1 組（監視スレッド 0 本）を確認。
  - **R4 契約テストの留保事項**: `AGRR_SERVER_CONTRACT_DOCKER_BUILD=1 scripts/run-rust-contract-tests.sh` は **165/170 GREEN**（スローテスト未検出）。残り 5 件は `Dockerfile.test`（`debian:bookworm-slim` / glibc 2.36）上でローカルの `lib/core/agrr`（glibc 2.38+ 要求）が起動できない既知のテストコンテナ環境差による `daemon_unavailable` であり、daemon 経由の R4 契約 5 件のみ本ローカル環境では未検証（別途 glibc 2.38+ のテスト環境または CI で確認する前提）。

---

## 5. TDD・検証計画

### 5.1 テスト案（RED → GREEN）

1. **`AgrrDaemonClient` 単一接続＆同期 I/O（Step 1 / `crates/agrr-adapters-agrr/src/daemon_client.rs`）**:
   - `execute_daemon_args_connects_exactly_once_per_request`: テスト用 `UnixListener` で `accept()` 回数をカウントし、`execute_daemon_args` 1 回あたりの接続が **ちょうど 1 回** であることを検証（現行は 3 回で RED）。
   - `execute_daemon_args_maps_stale_socket_to_not_running`: stale socket ファイル存在時に `AgrrDaemonError::NotRunning` になることを検証。
   - `execute_daemon_args_works_inside_current_thread_and_multi_thread_tokio_runtime`: `current_thread` / `multi_thread` の両 Tokio ランタイム内および同期テストからパニックせず動作することを検証（現行は `current_thread` で `block_in_place` がパニックして RED）。
   - `execute_json_command_connects_exactly_once`: 非同期版も 1 回接続＆stale socket で `NotRunning` になることを検証。
   - 既存 `task_schedule_progress_gateway_test.rs` が本当の `exit_code: 1` 応答経路を通って GREEN であることを確認。
2. **HTTP 圧縮（Step 2 / `crates/agrr-server/src/lib.rs`）**:
   - `Accept-Encoding: gzip` で JSON エンドポイント（32 バイト超）が `Content-Encoding: gzip` + `Vary: accept-encoding` を返し、展開後 JSON が期待通りであることを検証（RED → GREEN）。
   - `Accept-Encoding: br` で `Content-Encoding: br` を返し、展開後 JSON が期待通りであることを検証（RED → GREEN）。
   - `Accept-Encoding` 無しでは非圧縮で返ることを検証。
   - `image/jpeg`（32 バイト超）に `Accept-Encoding: gzip` を付けても非圧縮のままであることを検証。
   - `build_app(state)` 経由で `/cable` に `Accept-Encoding: gzip` ヘッダ付き WebSocket 接続して `welcome` フレームを受信できることを検証。
3. **`JobChainDispatcher` 共有ランタイム（Step 3 / `crates/agrr-server/src/jobs.rs`）**:
   - 複数生成した `JobChainDispatcher` が同一の Tokio `runtime::Id` を共有することを検証（現行は別 Runtime 生成のため RED）。
   - `with_handle` に渡した明示的 `Handle` 上でジョブステップが実行されることを検証。
   - `#[tokio::test]` 内で `JobChainDispatcher` を生成・実行・drop してもパニックしないことを検証。
   - 既存 5 テスト + `optimization_job_chain.rs` + `cable.rs` + `state.rs` がすべて GREEN であることを検証。

### 5.2 回帰・ビルド検証

- 個別テスト: `cargo test -p agrr-adapters-agrr`, `cargo test -p agrr-server`
- 標準テストゲート（`test-common`）: `.cursor/skills/test-common/scripts/run-test-rust-domain.sh` → `scripts/run-rust-contract-tests.sh`（スローテスト検知含む）
- リリースビルド前後比較: `cargo build --release -p agrr-server -p agrr-migrate` の所要時間・バイナリサイズ、`Dockerfile.agrr-server` ビルドおよび `.cursor/skills/dev-docker/scripts/rebuild-restart.sh` 後の疎通確認。

---

## 6. 実装ステップ

1. **Step 1（`AgrrDaemonClient`）**: 接続回数カウント・`current_thread` 実行の RED テストを追加 → 事前 `daemon_running()` 削除＆同期 `std::os::unix::net::UnixStream` 直接通信で GREEN。
2. **Step 2（HTTP 圧縮）**: `build_app(state)` 抽出・圧縮と `/cable` 非干渉の RED テストを追加 → `CompressionLayer`（低 CPU 品質設定）＋ `/cable` 分離で GREEN。
3. **Step 3（`JobChainDispatcher` 統合）**: 共有 `runtime::Id`・`with_handle`・async drop 安全性の RED テストを追加 → `OnceLock<Runtime>` 共有ハンドル＋永久スレッド撤去で GREEN。
4. **Step 4（`[profile.release]`）**: 変更前計測 → ルート `Cargo.toml` に `[profile.release]` 追加 → 変更後計測（ビルド時間・バイナリサイズ）と全体回帰・Docker 再ビルド検証。

---

## 7. リスク・未確定事項

| # | リスク / 未確定事項 | 対策 |
|---|---|---|
| R1 | `CompressionLayer` と WebSocket (`/cable`) またはクライアント（テストの `reqwest` / Angular）の非互換 | `build_app` で `/cable` を `CompressionLayer` の外側に分離し、`Accept-Encoding: gzip` 付き WS テストおよび R4 契約テスト全件で検証する |
| R2 | `JobChainDispatcher` をメインランタイムに統合すると、ジョブ内の同期処理が HTTP ワーカーを圧迫する恐れがある | 課題 03（`spawn_blocking`）が完了するまでは「ジョブ専用ランタイムを 3 つ → 1 つに統合（計 4 → 2）」に留め、`with_handle` で将来統合の余地だけ残す |
| R3 | `[profile.release]` で `lto = "thin"` や `codegen-units = 1` を入れると Docker ビルドが長くなる | まず `lto = "thin"` + `strip = "debuginfo"` のみで前後計測し、ビルド時間増加が許容範囲（目安 +30% 以内）であることを確認する |
| R4 | `AgrrDaemonClient` のソケット読み込みにタイムアウトが無い場合、daemon ハング時にスレッドが永久待機する | 長時間最適化を壊さないよう Step 1 では現行仕様を維持し、タイムアウト導入は実運用計測のうえ別件で検討する |
| R5 | Brotli デフォルト品質（level 11 相当）が 2 vCPU の Cloud Run を圧迫し逆に遅延する | `tower-http` の `CompressionLevel` を確認し、動的 API 向けの低 CPU 設定（`Fastest` 相当）を明示する |
| R6 | `JobChainDispatcher` 変更により `#[tokio::test]` 内 drop パニックや非 Tokio CLI（`optimization-chain-run`）破壊が起きる | `OnceLock<Runtime>` 共有ハンドル方式を採用し、drop パニックと非 Tokio 起動の双方を構造的に回避・テスト検証する |
| R7 | `task_schedule_progress_gateway_test.rs` の 1 回 `accept()` テストが 1 接続化で初めて本応答経路を通る | Step 1 で `cargo test -p agrr-adapters-agrr` を即時実行し、実応答パース経路まで GREEN であることを確認する |

---

## 8. 受け入れ条件

1. `AgrrDaemonClient::execute_daemon_args` / `execute_json_command` の 1 回あたりの Unix ソケット接続回数が 3 回 → 1 回になり、stale socket・リトライ・Tokio 内外呼び出しテストがすべて GREEN。
2. `Accept-Encoding: gzip` / `br` で JSON API（32 バイト超）が圧縮応答を返し、`Accept-Encoding` 無し・画像バイナリ・WebSocket (`/cable`) に悪影響がない。
3. `AppState` 初期化時に生成されるマルチスレッド Tokio Runtime 数が 4 つ → 2 つ（HTTP 1 + 共有 Job 1）に削減され、永久 `pending()` スレッドが撤去され、`jobs.rs`・`cable.rs`・`optimization_job_chain.rs` がすべて GREEN。
4. ルート `Cargo.toml` に `[profile.release]` が設定され、リリースバイナリサイズ削減とビルド時間許容内が実測で確認されている。
5. `cargo test -p agrr-adapters-agrr`・`cargo test -p agrr-server`・`run-test-rust-domain.sh`・`scripts/run-rust-contract-tests.sh`（スローテスト検知含む）がすべて GREEN。

---

## 9. 関連課題との依存

- **課題 03（非同期ワーカーからのブロッキング分離）**: `JobChainDispatcher` をメインランタイムまで統合するか、ジョブ専用 1 ランタイムに留めるかは課題 03 の進捗に依存する（R2）。また `AgrrDaemonClient` の同期化は課題 03 のブロッキングプール経由呼び出しと整合する。
