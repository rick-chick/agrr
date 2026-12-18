# 01: SQLite 接続プール化と接続単位 PRAGMA の適用（元項目 #1）

- 状態: **実装・検証完了**
- 対象:
  - `crates/agrr-adapters-sqlite/src/pool/mod.rs`
  - `crates/agrr-adapters-sqlite/src/pool/scope.rs`
  - 手動 `BEGIN IMMEDIATE` 統一対象（4 ファイル）:
    - `crates/agrr-adapters-sqlite/src/backdoor/application_database_clear_gateway.rs`
    - `crates/agrr-adapters-sqlite/src/field_cultivation/field_cultivation_sync_gateway.rs`
    - `crates/agrr-adapters-sqlite/src/organization/organization_sqlite_gateway.rs`
    - `crates/agrr-adapters-sqlite/src/user_account/user_account_sqlite_gateway.rs`
- 影響度: **大（High）**

---

## 1. 概要

`SqlitePool` は名前上プールだが、実態は接続を一切保持せず、クエリ（`with_read` / `with_write` / `with_write_transaction`）ごとに毎回 `Connection::open()` で SQLite ファイルを開いて即クローズしている。さらに `scripts/db_bootstrap_common.sh` で起動時に設定している `PRAGMA synchronous = NORMAL` や `PRAGMA wal_autocheckpoint = 1000` は SQLite の仕様上**接続単位でリセットされる**ため、実行中の `agrr-server` 接続には適用されておらず、運用方針（`docs/ops/litestream-rpo-rto-runbook.md`）に反して `synchronous = FULL` で動作している。

---

## 2. 現状（確認済み事実）

| 項目 | 事実 | 根拠 |
|---|---|---|
| プール構造 | `SqlitePool` は `database_path: Arc<String>` と `write_lock: Arc<Mutex<()>>` のみを保持し、接続インスタンスを保持しない | `crates/agrr-adapters-sqlite/src/pool/mod.rs:12-16` |
| 毎クエリの接続開閉 | `with_read` / `with_write` / `with_write_transaction` / `with_write_transaction_scoped` が毎回 `self.open_connection()` を呼んでクロージャ終了後に `Connection` をドロップする | `crates/agrr-adapters-sqlite/src/pool/mod.rs:37-126` |
| 毎クエリの環境変数参照 | `open_connection()` 内で毎回 `std::env::var("SQLITE_BUSY_TIMEOUT_MS")` をパースして `busy_timeout` を設定している（テストでの動的書き換えは 0 件） | `crates/agrr-adapters-sqlite/src/pool/mod.rs:139-147` |
| 接続時の PRAGMA 未設定 | `open_connection()` は `busy_timeout` 以外の一切の PRAGMA（`synchronous`, `temp_store`, `cache_size`, `mmap_size`, `query_only` 等）を実行しない | `crates/agrr-adapters-sqlite/src/pool/mod.rs:139-147` |
| 起動スクリプトの PRAGMA と起動順 | `start_agrr_server.sh` は `litestream restore` を同期完了後に `run_db_bootstrap_post_restore`（`agrr-migrate` → `apply_pragmas` → `litestream replicate`）をバックグラウンド起動しつつ `exec agrr-server` する。`apply_pragmas` のうち永続化されるのは `journal_mode = WAL` のみ | `scripts/start_agrr_server.sh:61-70`, `scripts/db_bootstrap_common.sh:251-257` |
| 運用方針との乖離 | 運用ドキュメントは「`synchronous = FULL` は不採用（レイテンシ・スループット劣化）」「`WAL + synchronous = NORMAL` を維持する」と明記している | `docs/ops/litestream-rpo-rto-runbook.md:63-77` |
| ネストトランザクション | `scope.rs` が `thread_local! { static WRITE_SCOPE: RefCell<Option<Connection>> }` を使い、同一スレッド内の再入 `with_read` / `with_write` を単一トランザクション接続にルーティングしている | `crates/agrr-adapters-sqlite/src/pool/scope.rs:6-46` |
| 手動 `BEGIN IMMEDIATE` とロールバック漏れ | 4 ゲートウェイが `with_write*` 内で手動 `BEGIN IMMEDIATE` / `COMMIT` しており、うち 3 箇所はエラー時の `ROLLBACK` 漏れがある（常駐書き込み接続化で未終了トランザクション残留の原因になる） | `application_database_clear_gateway.rs:21-28`, `field_cultivation_sync_gateway.rs:121-206`, `organization_sqlite_gateway.rs:140-156`, `user_account_sqlite_gateway.rs:77-86` |
| DB ファイル差し替え・`:memory:`・`foreign_keys` | テスト内の `remove_file` は全て `SqlitePool::new` 前。`SqlitePool::new(":memory:")` は 0 件。本番コードでの `PRAGMA foreign_keys` 切替は 0 件 | コードベース全件調査で確認済み |
| スコープ外として確認済み | `FieldCultivationClimateSourceSqliteGateway`（`climate_source_gateway.rs:30`）の直接 `Connection::open` 化、および高頻度認証クエリの `prepare_cached` 化は本課題スコープ外。`prepare_cached` は課題 05 の完了条件にもしない（05 の不採用） | 協議決定 |

---

## 3. 影響範囲とボトルネックの仕組み

1. **接続開閉コストの蓄積**: 1 回の HTTP リクエスト（例: `private_plan_data`）では、セッション認証（`session_auth.rs`）→ 計画ヘッダ取得 → ワークベンチ読込 → 作物一覧取得と、複数回の `with_read` が呼ばれる。そのたびにファイル open/close、SQLite スキーマ（`sqlite_master`）の再パース、ページキャッシュおよびプリペアドステートメントキャッシュの破棄が発生する。
2. **書き込み fsync オーバーヘッド**: `synchronous = FULL`（デフォルト）では WAL フレーム書き込み＋チェックポイント時に毎回 fsync が走り、最適化チェーンの進行状態更新・作業記録保存・スケジュール再生成などの連続書き込みが著しく遅延する。
3. **読み取りキャッシュヒット率の喪失**: 接続が 1 クエリで即破棄されるため、SQLite のインメモリページキャッシュが一切再利用されず、OS ページキャッシュからのコピーと B-tree ページデコードが毎回やり直される。

---

## 4. 合意済み対応方針（確定設計）

### 4.1 接続アーキテクチャ（標準ライブラリベース軽量プール・依存追加なし）

外部クレート（`r2d2` 等）は追加せず、`std::sync::{Arc, Condvar, Mutex}` で `SqlitePool` を実装する。既存の公開 API（`SqlitePool::new`, `from_env`, `database_path`, `with_read*`, `with_write*`, `with_write_transaction*`, `with_transaction_scope`）は後方互換を維持する。

- **読み取り接続プール（最大 8 本・遅延オープン）**:
  - `DEFAULT_READ_POOL_SIZE: usize = 8`（`SqlitePoolConfig` または設定ビルダーでテスト・調整可能）。
  - `Mutex<ReadPoolState>`（`idle: Vec<Connection>`, `created: usize`）＋ `Condvar` で管理し、RAII 借用ガード（`ReadConnGuard`）の `Drop` で必ず返却・通知する。
  - 接続数が `max_size` 未満で `idle` が空のときは新規オープン（遅延作成）し、`max_size` 到達時はいずれかの接続が返却されるまで `Condvar` で待機する。
  - ロック保持中（`Mutex` 内）に `Connection::open` や PRAGMA 実行を行わない（`created` の予約後にロックを解放して接続を開き、失敗時は `created` をデクリメントして `notify_one()` する）。
- **単一常駐書き込み接続（遅延オープン・Litestream 単一 writer 整合）**:
  - `write_conn: Mutex<Option<Connection>>` で単一書き込み接続を直列化＋再利用する。
  - **パニック安全・トランザクション保護**:
    - `with_write_transaction` / `with_write_transaction_scoped` は RAII `Drop` ガード（`WriteTransactionGuard`）で `scope::enter(conn)` を管理する。正常終了時は `COMMIT`（失敗時 `ROLLBACK`）、エラー・パニック巻き戻し時は `Drop` 内で確実に `scope::take()` → `!conn.is_autocommit()` なら `ROLLBACK` → 健全な接続（`conn.is_autocommit() == true`）のみ `write_conn` へ返却し、復旧不能な接続は破棄（`None` にして次回再オープン）する。
    - `with_write` でも返却前に `!conn.is_autocommit()` を検出し、未終了トランザクションが残っていれば `ROLLBACK`（失敗時は接続破棄）する安全装置を入れる。
    - `Mutex` の poison 対策として、パニック巻き戻し時のガード処理により常駐接続スロットを健全な状態に保ち、`into_inner()` あるいは未 poison の状態を維持して後続呼び出しがデッドロック・永続エラーにならないようにする。
- **環境変数の事前読み込み**:
  - `SQLITE_BUSY_TIMEOUT_MS` は `SqlitePool::new` 時に 1 回だけ読み込んで保持する（未設定・不正値時は `DEFAULT_BUSY_TIMEOUT_MS = 20_000`）。
  - テスト・設定用に `SqlitePoolConfig` と `SqlitePool::with_config(path, config)` を提供する。
- **観測性（テスト向け）**:
  - `open_count`（`AtomicUsize`）を保持し、テストから接続再利用（実際の `Connection::open` 回数）を検証可能にする。

### 4.2 接続初期化 PRAGMA（確定セット・適用順厳守）

全接続オープン時に、起動直後の `agrr-migrate` 等とのロック競合を防ぐため **必ず `busy_timeout` を最初に設定**する。

1. **最優先（全接続）**:
   ```sql
   PRAGMA busy_timeout = <configured_ms>;
   ```
2. **書き込み接続のみ（`:memory:` / `file::memory:` 以外）**:
   ```sql
   PRAGMA journal_mode = WAL;
   ```
3. **共通（全接続）**:
   ```sql
   PRAGMA synchronous = NORMAL;
   PRAGMA temp_store = MEMORY;
   PRAGMA cache_size = -16000;      -- 約 16MB / 接続（最大 9 接続 × 16MB ≒ 144MB ≪ 2GiB）
   ```
   - `:memory:` 以外では追加で:
   ```sql
   PRAGMA mmap_size = 134217728;    -- 128MB
   ```
4. **読み取り接続のみ**:
   ```sql
   PRAGMA query_only = ON;
   ```
5. **現状維持とする項目**:
   - `PRAGMA wal_autocheckpoint`: デフォルト `1000` を維持（上書きしない／現行 `db_bootstrap_common.sh` と整合）。
   - `PRAGMA foreign_keys`: 一律有効化せず現状維持（既存テスト・データ互換）。

### 4.3 手動 `BEGIN IMMEDIATE` の統一（確定スコープ）

常駐書き込み接続での未終了トランザクション残留を根絶するため、以下の 4 箇所を `with_write_transaction` / `with_write_transaction_box` へ統一する。

1. `crates/agrr-adapters-sqlite/src/backdoor/application_database_clear_gateway.rs`
2. `crates/agrr-adapters-sqlite/src/field_cultivation/field_cultivation_sync_gateway.rs`
3. `crates/agrr-adapters-sqlite/src/organization/organization_sqlite_gateway.rs`
4. `crates/agrr-adapters-sqlite/src/user_account/user_account_sqlite_gateway.rs`

### 4.4 `LAYER-RULES.md` との整合

- 変更は `crates/agrr-adapters-sqlite` 内に閉じる。`crates/agrr-domain` のトレイト・Interactor・DTO には一切変更を加えない。

---

## 5. TDD・検証計画

### 5.1 ユニット・統合テスト（RED → GREEN）

対象ファイル: `crates/agrr-adapters-sqlite/src/pool/mod.rs`

1. **接続初期化 PRAGMA の検証**:
   - `pool_connection_applies_pragmas`: `with_write` / `with_read` 内で `PRAGMA synchronous == 1`（NORMAL）、`PRAGMA temp_store == 2`（MEMORY）、`PRAGMA busy_timeout == 設定値`、`PRAGMA cache_size == -16000`、読み取り接続で `PRAGMA query_only == 1`、書き込み接続で `PRAGMA query_only == 0` かつ `PRAGMA journal_mode == "wal"` であることを検証（現状は RED）。
2. **接続再利用の検証**:
   - `with_read_and_with_write_reuse_connections`: 複数回 `with_read` / `with_write` を呼んでも実際の `Connection::open` 回数がそれぞれ 1 回（合計 2 回）のまま増加しないことを検証（現状は RED）。
3. **パニック安全性・ロールバック復旧**:
   - `with_write_transaction_recovers_after_panic` / `with_write_transaction_scoped_recovers_after_panic`: クロージャ内で `panic!` した後、`catch_unwind` 経由で後続の `with_write`・`with_read`・`with_write_transaction` がデッドロックやエラーを起こさず、かつパニック前の未コミット書き込みがロールバックされていることを検証。
4. **未終了トランザクション保護**:
   - `with_write_rolls_back_dangling_manual_transaction`: `with_write` 内で手動 `BEGIN IMMEDIATE` したまま `Err` を返しても、後続の `with_write_transaction` が正常に動作し、途中書き込みがロールバックされていることを検証。
5. **読み取り接続の書き込み拒否（`query_only = ON`）**:
   - `with_read_rejects_write_outside_transaction_scope`: トランザクションスコープ外の `with_read` で `INSERT` を試みると失敗することを検証（スコープ内の `with_read` は書き込み接続を共有するため既存通り）。
6. **並行読み書きストレステスト**:
   - `concurrent_reads_and_writes_complete_without_busy_errors`: 複数スレッドから同時に `with_read`（読み取り上限を超えるスレッド数）・`with_write`・`with_write_transaction` を大量発行し、`SQLITE_BUSY` やデッドロックなしにデータ整合性を保って完了することを検証。

### 5.2 回帰・ベンチマーク・Docker 検証

- `cargo test -p agrr-adapters-sqlite`
- `.cursor/skills/test-common/scripts/run-test-rust-domain.sh`
- `scripts/run-rust-contract-tests.sh`
- `.cursor/skills/test-common/scripts/run-test-frontend.sh`
- `test-slow-detection`（0.5s 閾値確認）
- 簡易マイクロベンチ（1,000 回連続 `with_read` / `with_write`）で変更前後の改善幅を計測・記録。
- `.cursor/skills/dev-docker/scripts/rebuild-restart.sh` 後、Docker コンテナ上で API 応答および Litestream レプリケーションに異常がないことを確認。

---

## 6. 実装ステップ

1. **Step 1（設計反映）**: 本ドキュメントに合意済み設計を確定記録。
2. **Step 2（RED テスト作成）**: `crates/agrr-adapters-sqlite/src/pool/mod.rs` に上記 5.1 の RED テストを追加し、意図通り失敗することを確認。
3. **Step 3（プール＋PRAGMA 実装・GREEN）**: `crates/agrr-adapters-sqlite/src/pool/mod.rs` と `scope.rs` に軽量読み取りプール・常駐書き込み接続・PRAGMA 初期化・RAII `Drop` ガードを実装し GREEN を確認。
4. **Step 4（手動トランザクション 4 箇所統一）**: 4 ゲートウェイを `with_write_transaction` / `with_write_transaction_box` へ統一し、全ゲートウェイテスト GREEN を確認。
5. **Step 5（全体回帰・計測・Docker 検証）**: 全テストスイート、遅延テスト検知、ベンチマーク計測、`rebuild-restart.sh` による Docker / Litestream 動作確認を実施。

---

## 7. リスク・対策

| # | リスク | 対策 |
|---|---|---|
| R1 | 手動 `BEGIN IMMEDIATE` のエラー時ロールバック漏れによる常駐接続破損 | 4 ゲートウェイを `with_write_transaction*` に統一＋`with_write` 返却時の `!conn.is_autocommit()` 自動ロールバック／破棄ガードで二重防御 |
| R2 | 接続数 × `cache_size` + `mmap_size` によるメモリ増加 | 読み取り上限 8 本＋書き込み 1 本の遅延オープン。キャッシュ上限 9 × 16MB ≒ 144MB（Cloud Run `2Gi` に対し余裕） |
| R3 | 起動直後のバックグラウンド `agrr-migrate` / `apply_pragmas` とのロック競合 | 遅延オープン＋全接続で `PRAGMA busy_timeout` を最優先適用してから他 PRAGMA を実行 |
| R4 | `with_write_transaction` の `thread_local!` スコープは課題 03（`spawn_blocking`）でスレッドを跨ぐと破綻する | 1 トランザクション全体（Interactor 呼び出し単位）を単一ブロッキングスレッド内で完結させる契約とする（課題 03 と整合） |

---

## 8. 受け入れ条件

1. `SqlitePool` の読み取り・書き込みが毎クエリ `Connection::open()` を行わず、標準ライブラリベースのプール／常駐接続を再利用する（新規クレート依存なし）。
2. サーバー接続で `PRAGMA busy_timeout`・`PRAGMA synchronous = NORMAL`・`PRAGMA temp_store = MEMORY`・`PRAGMA cache_size = -16000`・`PRAGMA mmap_size = 134217728`・読取接続 `PRAGMA query_only = ON`・書込接続 `PRAGMA journal_mode = WAL` が適用されていることがテストで確認できる。
3. ネストトランザクションのロールバック・パニック時復旧・未終了手動トランザクション保護・並行読み書きテストがすべて GREEN。
4. `crates/agrr-adapters-sqlite/src/` 内で `pool/` 配下（`pool/mod.rs`・`pool/scope.rs`）以外に `BEGIN IMMEDIATE` が残っていない。
5. `crates/agrr-domain` に変更がない。
6. `cargo test -p agrr-adapters-sqlite`・`run-test-rust-domain.sh`・`scripts/run-rust-contract-tests.sh`・`run-test-frontend.sh` がすべて GREEN で、遅延テストが増えていない。
7. Docker 環境（`rebuild-restart.sh` 済み）で正常起動し、Litestream レプリケーションにエラーが発生しない。

---

## 9. 関連課題との依存

- **課題 03（非同期ワーカーからのブロッキング分離）**: 本課題の `SqlitePool` 設計（特に `scope.rs` のスレッド親和性）が課題 03 の `spawn_blocking` 境界の前提になる。
- **課題 05（認証クエリ最適化）**: プール化は完了している。05 の役割協議は API キー検索を `api_key_hash` のユニークインデックス直引きに決め、`prepare_cached` は 05 の完了条件にしない。
- **別タスク候補**: `FieldCultivationClimateSourceSqliteGateway`（`climate_source_gateway.rs:30`）の `SqlitePool` 経由化。

---

## 10. 検証・計測結果（証跡）

### 10.1 マイクロベンチマーク（`--release`、WAL 有効一時 DB、各 1,000 回連続実行）

| 操作 | 変更前（毎クエリ `Connection::open` + `busy_timeout`） | 変更後（`SqlitePool` 常駐接続 + PRAGMA） | 改善倍率 |
|---|---:|---:|---:|
| `with_read` × 1,000（`SELECT COUNT(*)`） | 199.83 ms | **4.68 ms** | **42.7x** |
| `with_write` × 1,000（`INSERT`） | 254.58 ms | **17.55 ms** | **14.5x** |

### 10.2 テストスイート結果

| スイート | 結果 | 備考 |
|---|---|---|
| `cargo test -p agrr-adapters-sqlite pool::tests` | **18 passed / 0 failed** (0.01s) | PRAGMA（`mmap_size` 含む）・`:memory:` 分岐・接続再利用・`query_only`・パニック復旧・ネスト書込内 `with_read`・ネスト `COMMIT` 失敗時 `ROLLBACK`・異プール分離・並行読み書き。`pool/` の警告 0 件 |
| `cargo test -p agrr-server` | **620 passed / 0 failed** | 全件 GREEN |
| `.cursor/skills/test-common/scripts/run-test-rust-domain.sh` | **exit 0（全件 GREEN）** | `agrr-domain` + `agrr-migrate` |
| `TZ=UTC .cursor/skills/test-common/scripts/run-test-frontend.sh` | **544 files / 6,361 passed / 0 failed** | JST 環境では既存の日時フォーマットテスト 2 件がタイムゾーン差で失敗するため `TZ=UTC` で検証 |
| `AGRR_SERVER_CONTRACT_DOCKER_BUILD=1 scripts/run-rust-contract-tests.sh` | **165 passed / 5 failed** (16.15s) | SQLite プール起因 0 件。残り 5 件はいずれも test コンテナの glibc < 2.38 で `agrr` Python daemon が起動できず `daemon_unavailable` となる環境要因 |
| `test-slow-detection` | **`Slow tests detected` 0 件** | 全テストログで未検出 |

**既知の前提（本課題スコープ外）**:
- `cargo test -p agrr-adapters-sqlite` の全件並列実行では、本変更以前からの既存テスト問題 15 件（テスト DDL カラム不足 5 件、`weather_data` の並列 env 競合 5 件＝`--test-threads=1` で PASS、`backdoor` テストの固定 `/tmp` パス残存 5 件）が失敗する。本変更によるリグレッションではないため、本 PR スコープ外（別課題）とする。

### 10.3 Docker 再ビルド・Litestream 連携確認

- `docker compose build agrr-server` にて release イメージのビルド成功を確認。
- ホスト `:8080` が他プロセスで使用中だったため、`:18080` マッピングの隔離コンテナ（`agrr-agrr-server`）で `agrr-migrate schema run` → `litestream replicate`（v0.3.13）→ `agrr-server` を起動し以下を確認:
  - `GET /up`: `200 OK`
  - `GET /api/v1/public_plans/farms` 20 並列リクエスト: 全件 `200 OK`（0 ms 応答）
  - Litestream レプリケーション: `snapshot written`（24,966 B / 4.85 ms）・`wal segment written`（37,112 B / 2.84 ms）、エラーログ 0 件
