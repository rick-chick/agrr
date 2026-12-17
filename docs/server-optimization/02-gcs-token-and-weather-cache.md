# 02: GCS トークンキャッシュ・天気データキャッシュ＆並列取得（元項目 #2）

- 状態: 実装完了（Step 1〜5 実施済み）
- 対象: `crates/agrr-adapters-gcs/src/gcs_object_client.rs`, `crates/agrr-adapters-gcs/src/lib.rs`, `crates/agrr-adapters-gcs/src/weather_data_gcs_gateway.rs`, `crates/agrr-adapters-gcs/src/weather_year_cache.rs`（新規）, `crates/agrr-adapters-sqlite/src/weather_data/gcs_weather_test_support.rs`, `crates/agrr-adapters-sqlite/src/weather_data/weather_data_gateway_bundle.rs`, `crates/agrr-adapters-sqlite/src/weather_data/weather_bulk_metadata_gcs_sync.rs`, `crates/agrr-server/src/*`（`WeatherDataGatewayBundle::resolve` 呼び出し 13 箇所および `bin/optimization_chain_spike.rs`）
- 影響度: **大（High）**

---

## 1. 概要

本番環境（`WEATHER_DATA_STORAGE=gcs`）の気象データ取得・保存経路には、(a) GCS 操作のたびにメタデータサーバーへアクセストークンを HTTP 取得している、(b) 複数年にまたがる年次天気 JSON を直列ループで毎回 GCS からダウンロード＋JSON パースしている（キャッシュなし）、(c) `upsert_weather_data` で書き込んだ直後に同じ年次 JSON を GCS から読み直している、(d) `AppState` に共有インスタンスがあるにもかかわらず 10 箇所以上のハンドラ／ジョブで毎回 `WeatherDataGatewayBundle::resolve` を再生成している、という 4 つの明確な無駄がある。

---

## 2. 現状（確認済み事実）

| 項目 | 事実 | 根拠 |
|---|---|---|
| トークン毎 I/O 取得 | `read_object`, `write_object_with_content_type`, `delete_object`, `list_object_names` が毎回 `gcp_access_token(&self.http)` を呼び、`http://metadata.google.internal/.../token` へ HTTP GET している（キャッシュなし） | `crates/agrr-adapters-gcs/src/gcs_object_client.rs:65,101,128,150,265-282` |
| 年次ファイル直列取得 | `weather_data_for_period`, `weather_data_for_period_filtered`, `all_weather_data`, `min_max_date` が `for year in ...` で年ごとに直列 `read_year_file` を実行している | `crates/agrr-adapters-gcs/src/weather_data_gcs_gateway.rs:40-51,122-140,152-159,170-183` |
| インメモリキャッシュ不在 | `read_year_file` は毎回 GCS からバイト列を取得し `BTreeMap<String, Value>` へ JSON パースしている。確定済みの過去年でもキャッシュされない | `crates/agrr-adapters-gcs/src/weather_data_gcs_gateway.rs:188-198` |
| upsert 直後の二重読込 | `WeatherDataGatewayBundle::upsert_weather_data` は `gcs.upsert_weather_data`（既存年 JSON 読込→マージ→書込）の直後に `refresh_bulk_metadata_after_upsert` を呼び、同じ年ファイルを再度 `gcs.read_year_file` で GCS から読み込んでいる | `crates/agrr-adapters-sqlite/src/weather_data/weather_data_gateway_bundle.rs:347-350`, `crates/agrr-adapters-sqlite/src/weather_data/weather_bulk_metadata_gcs_sync.rs:49-58,70-83` |
| `WeatherDataGatewayBundle` の都度再生成 | `AppState.weather_data` に共有インスタンスが存在するにもかかわらず、サーバー内 10 箇所以上（`internal_farms.rs`, `masters_farm_temperature_chart.rs`, `field_cultivation_climate.rs`, `optimization_chain_run.rs` 等）で毎回 `WeatherDataGatewayBundle::resolve(pool.clone())` を呼んでいる | `crates/agrr-server/src/state.rs:24,78`, `crates/agrr-server/src/masters_farm_temperature_chart.rs:49`, `crates/agrr-server/src/field_cultivation_climate.rs:170`, `crates/agrr-server/src/optimization_chain_run.rs:96,220,302,364` ほか |
| 予測天気ストアも同一クライアント | `PredictedWeatherGcsStoreGateway` も `GcsObjectClient` を使うため、トークン未キャッシュの影響を受ける | `crates/agrr-adapters-gcs/src/predicted_weather_store_gateway.rs:19,38-80` |

**未確認事項**:
- 本番 GCS の 1 オブジェクトあたりの平均サイズ・RTT、および `temperature_chart` / `climate_data` / 最適化での年数分布と実測レイテンシは未計測。
- テストの `GcsIoSnapshot`（`gcs_io_counters.rs`）が実 I/O カウントを前提にしている箇所の洗い出しは未完。

---

## 3. 影響範囲とボトルネックの仕組み

1. **RTT の倍増**: 例えば 10 年分の天気データを取得する場合、現状は「メタデータサーバー HTTP × 10 回 + GCS オブジェクト GET × 10 回 = 計 20 回の直列 HTTP リクエスト」が発生する。トークンキャッシュ＋並列取得だけでネットワーク待ち時間を大幅に短縮できる。
2. **チャート・気候 API の体感遅延**: `GET /api/v1/masters/farms/{id}/temperature_chart` や `GET .../field_cultivations/{id}/climate_data` は複数年（あるいは直近 1〜数十年）の天気データを参照するため、同じ農場の再表示でも毎回 GCS から再ダウンロード・再パースが走る。
3. **キャッシュ導入の前提条件**: `WeatherDataGatewayBundle` を毎リクエスト `resolve()` で再生成している現状のままでは、ゲートウェイインスタンスにキャッシュを持たせてもリクエスト間で共有されない。`AppState` の共有インスタンスを使う（またはプロセス共有キャッシュにする）整理が同時に必要。

---

## 4. 対応方針（確定設計）

`crates/agrr-domain` は一切変更せず、すべての最適化をアダプタ／エッジ層（`agrr-adapters-gcs` / `agrr-adapters-sqlite` / `agrr-server`）に閉じる。

### 4.1 GCP アクセストークンの有効期限付きキャッシュ（Step 1）

- `crates/agrr-adapters-gcs/src/gcs_object_client.rs` にプロセス共有の `GcpTokenCache`（`Arc<GcpTokenCache>`）を導入する。`GcsObjectClient::new()` は `OnceLock<Arc<GcpTokenCache>>` を共有参照するため、`WeatherDataGcsBulkGateway`・`PredictedWeatherGcsStoreGateway`・`WorkRecordPhotoGcsStore` の 3 ストアすべてでトークン取得を共有できる。
- 内部構造:
  - `cached: RwLock<Option<CachedToken>>`（`token: String`, `expires_at: Instant`）— キャッシュヒット時は読取ロックのみ。
  - `refresh_lock: Mutex<()>` — 期限切れ時の同時リフレッシュを double-checked locking で 1 回に集約する。
  - テスト分離のため、トークン fetcher と時刻供給（`now`）を差し替え可能な内部コンストラクタを用意し、グローバル状態に依存せずユニットテストできる構造にする。
- メタデータレスポンスの `access_token` と `expires_in`（秒、`u64`）を検証し、`expires_in == 0` や欠損時は `WeatherDataGcsError::AuthFailed` で **fail-closed** とする（キャッシュを汚染しない）。
- 有効期限は `now + Duration::from_secs(expires_in.saturating_sub(60))`（60 秒安全マージン）。
- **401 Unauthorized 時のリトライ**: `read_object` / `write_object_with_content_type` / `delete_object` / `list_object_names`（各ページリクエスト）で HTTP 401 を受けた場合、キャッシュ内の同一トークンのみ無効化し、**1 回だけ**再取得してリトライする。リトライでも失敗した場合はそのままエラーを返す（fail-closed）。

### 4.2 `upsert_weather_data` 直後の GCS 二重読込の解消（Step 2）

- `WeatherDataGcsBulkGateway` に `upsert_weather_data_returning_year_files(&self, weather_data_dtos: &[WeatherData], weather_location_id: i64) -> Result<BTreeMap<i32, BTreeMap<String, Value>>, WeatherDataGcsError>` を追加する（既存の `upsert_weather_data` は内部でこれを呼んで `Ok(())` を返し後方互換を維持）。
- **lost-update 防止**: `upsert` 内の既存年ファイル読込はキャッシュを迂回して GCS から直接読み込み、マージ→`write_year_file` 成功後にキャッシュへ write-through 更新し、マージ済みマップを戻り値で返す。
- `crates/agrr-adapters-sqlite/src/weather_data/weather_bulk_metadata_gcs_sync.rs` に `refresh_bulk_metadata_from_year_files(store, weather_location_id, year_files)` を追加し、`WeatherDataGatewayBundle::upsert_weather_data` が GCS 再読込なしで `weather_locations.bulk_*` を更新するようにする。

### 4.3 `WeatherDataGatewayBundle` の `AppState` 共有化（Step 3）

- `crates/agrr-server/src/` 内で都度 `WeatherDataGatewayBundle::resolve(...)` を呼んでいる **13 箇所**を、`AppState.weather_data: Arc<dyn WeatherDataGateway>` の共有参照へ統一する：
  - `internal_farms.rs`（3 箇所）
  - `masters_farm_temperature_chart.rs`（1 箇所）
  - `field_cultivation_climate.rs`（1 箇所）
  - `work_record_climate_snapshot.rs`（1 箇所: `WorkRecordClimateSnapshotService` に `Arc<dyn WeatherDataGateway>` を保持）
  - `adjust_weather_prediction.rs`（1 箇所: `SqliteAdjustWeatherPredictionGateway` / `OwnedWeatherPredictionService` に `Arc<dyn WeatherDataGateway>` を保持）
  - `optimization_chain_run.rs`（4 箇所: `run_bootstrap_step` / `load_chain_plan_snapshot` / `run_fetch_weather_step` / `run_weather_prediction_step`。CLI・既存単体テスト向け `pub fn load_chain_context(pool, plan_id)` は後方互換を維持）
  - `farm_weather_fetch.rs`（1 箇所）
  - `scheduler_weather_update.rs`（1 箇所）
- CLI バイナリ（`crates/agrr-migrate/src/weather.rs`, `crates/agrr-server/src/bin/optimization_chain_spike.rs`）は `AppState` を持たない単発実行のため `resolve()` のまま維持する。

### 4.4 年次天気データの有界 LRU＋TTL＋write-through キャッシュ（Step 4）

- 新規内部モジュール `crates/agrr-adapters-gcs/src/weather_year_cache.rs` を追加し、`WeatherDataGcsBulkGateway` インスタンスが所有する（グローバル静的変数にしない）。
- **格納形式・実装**:
  - キー: `(weather_location_id: i64, year: i32)`、値: `Arc<BTreeMap<String, Value>>`。
  - 外部クレートは追加せず、標準ライブラリのみ（`Mutex<LruYearCache>` — `HashMap<(i64, i32), CacheEntry>` + 単調増加の `access_seq: u64` による LRU 追い出し）で実装する。
- **デフォルト設定（`WeatherYearCacheConfig`）**:
  - `enabled`: リモート GCS モード（`config.use_http && config.local_root.is_none()`）で `true`、ローカル FS モード（`config.local_root.is_some()`）はデフォルト **`false`（バイパス）**。
    - ※ R4 契約テスト（`crates/agrr-r4-contract/tests/support.rs`）が起動中の `agrr-server` に対して `WEATHER_DATA_LOCAL_ROOT` 配下の JSON ファイルを外部プロセスから直接書き込むため、ローカル FS モードでのバイパスが必須。
    - ※ ユニットテスト用に `WeatherDataGcsBulkGateway::with_cache_config(...)`（およびテスト用時刻注入）を用意し、ローカル FS 上でも決定的にキャッシュ挙動をテストできるようにする。
  - `max_entries`: `500`（1 年 ≒ 数十 KB のため上限でも数十 MB 以内）。
  - `past_year_ttl`: `6 時間`（`year < current_year`）。
  - `current_or_future_year_ttl`: `10 分`（`year >= current_year`）。
  - `missing_year_ttl`: `2 分`（GCS 404 の空年をネガティブキャッシュし、過去年欠損の反復 404 GET を防止）。
- **エラー・書き込み整合性**:
  - JSON パースエラー・HTTP 通信エラー時はキャッシュしない（fail-closed）。
  - `upsert_weather_data` 書込成功時に当該 `(location_id, year)` をマージ済みマップで write-through 更新する（404 ネガティブキャッシュも即座に最新データで上書き）。

### 4.5 複数年キャッシュミス時の上限付き並列取得（Step 5）

- `WeatherDataGcsBulkGateway` に `read_year_files_cached(&self, weather_location_id: i64, years: &[i32]) -> Result<BTreeMap<i32, Arc<BTreeMap<String, Value>>>, WeatherDataGcsError>` を導入し、`weather_data_for_period` / `weather_data_for_period_filtered` / `all_weather_data` / `min_max_date` をすべてこれに統一する。
- 重複排除した対象年をまずキャッシュ参照してヒット分とミス分に分離：
  - ミス 0 件: 即返却。
  - ミス 1 件: そのまま同期実行（スレッド起動コスト回避）。
  - ミス 2 件以上: `MAX_CONCURRENT_YEAR_READS = 6` を上限に `std::thread::scope` + `AtomicUsize` インデックス配分で並列に GCS GET ＋ JSON パースする。
- **ログサフィックス引き継ぎ**: `crates/agrr-adapters-gcs/src/gcs_read_log.rs` の `LOG_SUFFIX` は `thread_local!` のため、親スレッドの現在値をクローンして各子スレッド入口で設定し、Drop ガードで終了時に必ず `None` へ戻す。
- 取得成功分はキャッシュへ格納し、1 件でもエラーが発生した場合は最初のエラーを返す（fail-closed）。

---

## 5. TDD・検証計画

### 5.1 ユニットテスト（RED → GREEN）

1. **Step 1 — トークンキャッシュ（`gcs_object_client.rs`）**:
   - 有効期限内の連続呼び出しでトークン取得が 1 回のみになる。
   - マージン差し引き後の期限超過で再取得される。
   - 取得失敗・`expires_in` 欠損/0 でキャッシュ汚染されず `AuthFailed` を返す。
   - 期限切れ時の並列アクセスで double-checked locking によりリフレッシュが 1 回に集約される。
   - HTTP 401 応答時にキャッシュ無効化＋1 回だけ再取得リトライして成功し、2 回目も 401 ならエラーで終了する。
2. **Step 2 — upsert 二重読込解消（`weather_data_gateway_bundle.rs`）**:
   - インスタンス単位カウンタ（`WeatherDataGatewayBundle::gcs_io_counts()` / `GcsObjectClient::io_counts()`）を使い、並列テスト間の干渉なく 1 年分の `upsert_weather_data` の GCS デルタが `(reads=1, lists=0, writes=1)` かつ SQLite メタデータ（`bulk_year_stats` / `bulk_earliest_date` / `bulk_latest_date`）が更新されることを検証。
   - 2 年分の `upsert_weather_data` で `(reads=2, lists=0, writes=2)` かつ両年のメタデータが更新されることを検証。
3. **Step 3 — `AppState.weather_data` 共有配線（`agrr-server`）**:
   - Fake / スパイ `WeatherDataGateway` を注入した `AppState` で代表ハンドラ／ジョブステップが `state.weather_data` を経由することを検証。
4. **Step 4 — 年次キャッシュ（`weather_year_cache.rs` / `weather_data_gcs_gateway.rs`）**:
   - 同一 `(location_id, year)` の 2 回目読込で `io_counts().0`（read 数）が増えない。
   - 404（空年）が `missing_year_ttl` 内は再読込されず、期限切れ後に再読込される。
   - 過去年（6h）と当年以降（10m）で異なる TTL が適用される。
   - `upsert_weather_data` は既存年を GCS 直接読込し、書込成功後にキャッシュへ write-through 反映され、直後の読込で最新データがキャッシュから返る。
   - 破損 JSON・非 UTF-8 バイト列エラー時はキャッシュされずエラーを返す（fail-closed）。
   - `max_entries` 超過時に LRU で最古アクセスエントリが追い出される。
   - `local_root.is_some()` のデフォルトコンストラクタではキャッシュがバイパスされる。
5. **Step 5 — 複数年並列取得（`weather_data_gcs_gateway.rs`）**:
   - 複数年（10 年分）の取得で年順・全日付の欠落なく結果が一致する。
   - キャッシュヒット年＋ミス年の混在でミス年のみ GCS read が実行される。
   - 複数年の中に破損 JSON が含まれる場合、適切に `Err` が返りエラー年はキャッシュされない。
   - 並列実行中に `gcs_read_log` の `thread_local` サフィックスが子スレッドへ引き継がれ、完了後にリークしない。

### 5.2 回帰確認

- `cargo test`（`agrr-adapters-gcs` / `agrr-adapters-sqlite` / `agrr-server`）→ `.cursor/skills/test-common/scripts/run-test-rust-domain.sh` → `scripts/run-rust-contract-tests.sh`（または `./bin/test`）→ `test-slow-detection`。
- 特に `weather_data_gateway_bundle.rs` の既存 `GcsIoSnapshot` テストと、`agrr-r4-contract` の `WEATHER_DATA_LOCAL_ROOT` 経由テストがすべて GREEN であることを確認する。

---

## 6. 実装ステップ

1. **Step 1（トークンキャッシュ）**: `gcs_object_client.rs` に有効期限付きトークンキャッシュ＋401 単回リトライを TDD で導入する。
2. **Step 2（upsert 二重読込解消）**: `WeatherDataGcsBulkGateway::upsert_weather_data_returning_year_files` と `refresh_bulk_metadata_from_year_files` を TDD で導入し、`WeatherDataGatewayBundle::upsert_weather_data` の再読込をなくす。
3. **Step 3（`WeatherDataGatewayBundle` の共有化）**: `crates/agrr-server/src` の 13 箇所で `AppState.weather_data` の共有参照を使うよう配線し、毎リクエストの `resolve()` を廃止する。
4. **Step 4（年次天気キャッシュ）**: `weather_year_cache.rs` と `WeatherDataGcsBulkGateway` 統合を TDD で実装する（有界 LRU・TTL・404 ネガティブキャッシュ・write-through・`local_root` バイパス）。
5. **Step 5（複数年並列取得）**: `read_year_files_cached` に `std::thread::scope`（上限 6 並列）＋ `gcs_read_log` サフィックス引き継ぎを TDD で実装する。
6. **最終検証**: 全 Rust テスト・R4 契約テスト・遅延テスト検知（`test-slow-detection`）を実行し、結果をドキュメント状態へ反映する。

---

## 7. リスク・未確定事項

| # | リスク / 未確定事項 | 対策 |
|---|---|---|
| R1 | 外部（`agrr-migrate` 等）が GCS の年次 JSON を直接書き換えた場合、インメモリキャッシュが一時的に古くなる | 過去年でも無期限にはせず TTL（6 時間）を設ける。`upsert_weather_data` 時はキャッシュ迂回で GCS 直接読込して lost-update を防ぐ |
| R2 | 複数インスタンス化（将来 `--max-instances > 1`）した場合のキャッシュ不整合 | 現状は SQLite + Litestream 構成のため `--max-instances 1` が前提（`_agrr-server-cloud-run.sh:140`）。当年以降 10 分・欠損 2 分の短 TTL で将来も安全側に倒す |
| R3 | テスト間のグローバル状態汚染・R4 契約テストの `WEATHER_DATA_LOCAL_ROOT` 外部書込 | トークンキャッシュはテスト用注入で分離。天気キャッシュはインスタンス所有かつ `local_root.is_some()` デフォルトバイパスで R4 契約テストを保護 |
| R4 | `reqwest::blocking` での並列取得は Tokio スレッド上で呼ぶと親スレッドが待機する | 同時上限を 6 に制限し、待機時間自体を 10 年直列 → 2 ラウンドへ短縮する。さらに課題 03（`spawn_blocking`）とそのまま共存できる |
| R5 | `std::thread::scope` 子スレッドで `gcs_read_log` の `thread_local!` サフィックスが欠落する | 親スレッドのサフィックスをクローンして子スレッド入口で設定し Drop ガードでクリアする |

---

## 8. 受け入れ条件

1. 有効期限内の連続 GCS リクエストでメタデータサーバーへのトークン取得が 1 回に抑えられ、401 時に 1 回だけ再取得リトライする（ユニットテスト GREEN）。
2. `WeatherDataGatewayBundle::upsert_weather_data` 後に同一年の GCS 再読込が発生しない（`io_counts()` / `gcs_io_counts()` テスト GREEN）。
3. `crates/agrr-server/src` の各ハンドラ／ジョブ（13 箇所）が `AppState` 共有の `weather_data` を使用している。
4. 年次天気キャッシュがヒット・404 短 TTL（期限切れ再読込含む）・書き込み時 GCS 直接読込＋write-through・有界 LRU・`local_root` デフォルトバイパスのすべてを満たす。
5. 複数年キャッシュミス時に上限付き並列取得が動作し、`gcs_read_log` サフィックスも欠落しない（複数年エラー時は年順で決定的）。
6. 対象クレートの全ユニットテスト（`agrr-domain` / `agrr-migrate` / `agrr-adapters-gcs` / `agrr-adapters-sqlite` `weather_data::` / `agrr-server`）・アーキテクチャガード・R4 契約テスト（`WEATHER_DATA_LOCAL_ROOT` 経路含む）・`test-slow-detection` が GREEN であること。
   - ※ ローカル実行時の環境注記: (a) `agrr-adapters-sqlite` 全体の別モジュール（`backdoor` / `crop_ai_upsert` / `rest_plan_read` / `task_schedule_timeline_read` / `climate_source_gateway`）に本件と無関係の既存失敗 10 件あり、(b) ローカル R4 テストコンテナ内で `lib/core/agrr`（Python 3.13）が `GLIBC_2.38` 不一致により起動せず `daemon_unavailable` となる 5 件以外は全 165 件 GREEN・slow 違反なし。

---

## 9. 関連課題との依存

- **課題 03（非同期ワーカーからのブロッキング分離）**: GCS クライアントを非同期 `reqwest::Client` 化する場合は、本課題のトークンキャッシュ（`tokio::sync::RwLock` vs `std::sync::RwLock`）および複数年並列取得と一体で設計すると二重実装を避けられる。
- **課題 01（SQLite プール化）**: `WeatherBulkMetadataStore` のメタデータ参照高速化と相乗効果がある。
