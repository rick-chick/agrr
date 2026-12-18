# 03: Axum 非同期ワーカーからの同期ブロッキング処理の分離（元項目 #3）

- 状態: **実装済み**。課題 01 完了・課題 04 完了後の再棚卸しと役割協議に従い、HTTP ランタイムの同期処理を `spawn_blocking` へ移した。
- 対象: HTTP ランタイム上の同期処理（`crates/agrr-server/src` のハンドラ・起動バックフィル・Masters 認証・`/cable` の同期区間）、ブロッキングプール上限（`main.rs` と `jobs.rs`）
- 影響度: **大（High）**
- 非対象（この課題では触らない）: `crates/agrr-domain` の async 化、GCS クライアントの async 化、ジョブランタイムと HTTP ランタイムの統合、`AgrrDaemonClient` の `block_in_place` 削除、課題 05 の認証クエリ重複解消

---

## 1. 概要

`agrr-server` の HTTP は Axum + Tokio マルチスレッドランタイムで動く。本番 Cloud Run は `--cpu 2` のため、HTTP ワーカーは既定で 2 本である。課題 04 でジョブチェーンの同期処理は共有ジョブランタイムの `spawn_blocking` へ移った。残っているのは **HTTP ランタイムのワーカー上で直接実行される同期 SQLite・`reqwest::blocking`・Unix ソケット接続・Turnstile の `join`** である。重いリクエストが 2 本重なると、`/up`・`/cable`・軽い API が同じワーカーのキューで待たされる。

ドメインの同期トレイトは維持する。オフロードはエッジ（ハンドラ境界）で、1 回の同期ユースケース実行につき `spawn_blocking` 1 回とする。

---

## 2. 現状（再確認済み）

| 項目 | 事実 | 根拠 |
|---|---|---|
| ジョブの同期ステップはオフロード済み | `run_blocking_in_span` が現在スパンを `spawn_blocking` 内へ入れる。天気・最適化・スケジュール再生成は `JobStep::blocking` / `blocking_after_delay` 経由 | `crates/agrr-server/src/jobs.rs:17-26`, `37-80`。呼び出しは `farm_weather_fetch.rs`・`scheduler_weather_update.rs`・`optimization_job_chain.rs`・`task_schedule_generation.rs`・`optimization_chain_run.rs` |
| ジョブは HTTP ランタイムと別 | `shared_job_runtime_handle()` が `OnceLock<Runtime>`（スレッド名 `agrr-job-worker`）。HTTP ワーカーを直接は塞がない。ブロッキングプールはランタイムごとに別 | `crates/agrr-server/src/jobs.rs:84-105` |
| 起動バックフィルは HTTP ワーカー上 | `run_http_server` が `tokio::spawn` で 3 つの同期関数を実行する。`spawn_blocking` ではない | `crates/agrr-server/src/lib.rs:124-137`。本体は `farm_weather_fetch.rs:288`、`personal_organization.rs:9`、`api_key_hash_backfill.rs:8` |
| HTTP ハンドラが同期 I/O を内包 | `async fn` の途中で SQLite・GCS・daemon を呼ぶ。Axum 0.8 はこれを自動で `spawn_blocking` しない | 例: `cultivation_plans.rs:55-92`、`field_cultivation_climate.rs:161-202`、`masters_farm_temperature_chart.rs:40-74` |
| GCS は同期 HTTP | `reqwest::blocking::Client`。ワーカー上での drop パニック回避のため、起動時に専用スレッドで初期化する | `crates/agrr-adapters-gcs/src/gcs_object_client.rs:109-124`、`crates/agrr-server/src/main.rs:3-6` |
| daemon は同期ソケット + ワーカー保護 | `execute_daemon_args` はマルチスレッドランタイム上では `block_in_place`、それ以外は直接実行。リトライ待ちは `std::thread::sleep`（100ms） | `crates/agrr-adapters-agrr/src/daemon_client.rs:60-95`。`daemon_running` はタイムアウト無しの `UnixStream::connect`（`daemon_client.rs:160-164`） |
| `block_in_place` を `spawn_blocking` 内から呼んでもパニックしない | Tokio 1.52.3 では、ブロッキングスレッドは `Handle` だけ入り `EnterRuntime` は未進入・ワーカーコア無し。`block_in_place` は「ランタイム外なのでそのまま実行」の分岐に入る | `tokio-1.52.3` `runtime/scheduler/multi_thread/worker.rs` の `(NotEntered, false)` 分岐。`runtime/blocking/pool.rs` の `rt.enter()` |
| Turnstile は別スレッドだが join で待つ | `std::thread::spawn` + `join`。HTTP ワーカーから呼ぶと、検証完了（タイムアウト 10 秒）までそのワーカーが戻らない | `crates/agrr-server/src/contact_message_turnstile.rs:161-185` |
| Masters 認証がハンドラより前に SQLite | `MastersUserId` の `from_request_parts` と `masters_rate_limit::middleware` が、ハンドラ本体の前に同期で `resolve_masters_principal` を実行する | `masters_auth.rs:131-151`、`masters_rate_limit.rs:153-176` |
| `/cable` は非同期ループの中に同期 DB | アップグレード前の `resolve_cable_session` と購読時の gateway 読みがソケットタスクと同じワーカーで動く。`with_write` は `#[cfg(test)]` のフィクスチャだけで、本番ソケットループには無い | `cable.rs` の `resolve_cable_session` と `handle_subscribe` |
| OAuth は async HTTP と同期 DB が混在 | トークン交換と userinfo は `.await`。その後の `process_google_callback` は同期 SQLite | `auth.rs:115-162` |
| 書き込みトランザクションはスレッドローカル | `scope.rs` の `thread_local!` が同一スレッドのネストした `with_read` / `with_write` を 1 本の接続に束ねる | `crates/agrr-adapters-sqlite/src/pool/scope.rs:6-8`。読み取りプール上限は 8（`pool/mod.rs:11`） |
| 本番の CPU と起動プローブ | `--cpu 2`、`--memory 2Gi`、`--max-instances 1`、`--min-instances 0`。startup probe は `GET /up`（timeout 5s） | `.cursor/skills/deploy-server/scripts/_agrr-server-cloud-run.sh:137-147` |
| `#[tokio::main]` はブロッキング上限を指定できない | 使用中の `tokio-macros` 2.7 の属性は `flavor` と `worker_threads` のみ。ブロッキングスレッド上限は既定 512 のまま | `crates/agrr-server/src/main.rs:3`、`tokio-macros-2.7.0` `entry.rs` |

**未計測**: 本番トラフィックで `/up` の P99 が実際にどれだけ跳ねるかは Cloud Monitoring 未照会。本計画はコード上のブロッキング位置と Tokio のスレッドモデルから決める。

---

## 3. 影響

1. HTTP ワーカーが 2 本とも同期 I/O で止まると、`/up`（起動プローブ timeout 5 秒）、`/cable` のフレーム、認証だけの軽い API が同じランタイムのキューに並ぶ。
2. 読み取りプール（8 本）や書き込み接続の `Mutex` / `Condvar` 待ちも、待ち側が HTTP ワーカーだとワーカーを占有する。重い処理だけを逃がし、軽い DB ハンドラをワーカーに残すと、プール枯渇時に軽いリクエストが再びワーカーを止める。
3. 起動直後のバックフィル 3 本は `tokio::spawn` のため HTTP ワーカーを使う。コールドスタート（`min-instances 0`）で startup probe と競合する。
4. ジョブ側は別ランタイムのブロッキングプールにいる。ここを二重に `spawn_blocking` すると、上限到達時に外側のブロッキングスレッドが内側の枠を待つ。

---

## 4. 役割協議

| 役割 | 見ているもの | 主張 |
|---|---|---|
| ランタイム | Tokio ワーカー、`block_in_place`、Cloud Run 2 vCPU / 2Gi | 長い同期 I/O を先に逃がす。ワーカー数を増やす代案は取らない（止まっているワーカーはソケットを進めない）。既定 512 本のブロッキングスレッドは 2Gi ではスタックだけで過大になり得るので、移す前に上限を切る |
| エッジ / CA | `LAYER-RULES` R1・R7、ハンドラの所有権 | ドメインは同期のまま。Interactor と Gateway の構築はクロージャの中で行い、`AppState` の clone と入力 DTO だけを move する。`async fn` 全体を包むのは `.await` が無いハンドラに限る |
| SQLite | `scope.rs` の `thread_local!`、読み取りプール 8 | クエリごとの `spawn_blocking` は禁止。1 ユースケース = 1 クロージャ = 1 スレッド。軽い DB を恒久的にワーカーへ残すのは、プール待ちがワーカーに戻るため不採用 |
| 観測 / テスト | 既存の `run_blocking_in_span`、R4、起動プローブ | スパン伝播の実装は増やさない。HTTP は `JoinError` を 500 に変換する薄いラッパだけ足す。`/up` 即応の証明は本番ハンドラの遅延ではなく、`worker_threads(2)` 上のフィクスチャで行う |

### 4.1 採用

- 既存の `jobs::run_blocking_in_span` を唯一の `spawn_blocking` + スパン伝播にする。HTTP 用には、その `JoinError` を 500 応答へ写す関数を 1 つ足す。
- 包む位置は HTTP の入口（ハンドラ本体、extractor、ミドルウェアの同期区間、起動タスク）だけ。`JobStep::blocking` の内側からは呼ばない。
- 実装順は「上限を切る → 起動バックフィルと外部 I/O → 残りの同期 DB」。軽い DB を残す恒久例外は置かない。
- `block_in_place` は残す。`spawn_blocking` 内から呼んでも Tokio 1.52.3 ではパニックしない。ワーカー上に呼び残しがあっても飢餓防止が残る。
- ジョブランタイムは HTTP ランタイムへ統合しない（課題 04 の R2 は本課題の完了条件にしない）。

### 4.2 不採用

- ドメインの Interactor / Gateway トレイトを `async fn` にする。
- `worker_threads` を増やすことで飢餓を回避する。
- GCS の `reqwest::blocking` を async クライアントへ書き換える。
- ハンドラ 1 本ごとに別のオフロード方式を発明する。
- `#[tokio::main]` のままブロッキング上限を後回しにする（マクロが上限を受け取れない）。

---

## 5. 合意した対応

定数 `MAX_BLOCKING_THREADS = 16` を `agrr-server` に 1 つ置く。根拠は読み取りプール 8 と最適化チェーン同時実行 5（`state.rs` の `DEFAULT_OPTIMIZATION_MAX_CONCURRENT_CHAINS`）を同時に載せつつ、512 本（スタック既定 2MiB なら約 1GiB）を避けるため。上限超過分は Tokio のブロッキングキューで待つ。待ちはワーカーではなくキューに乗る。

### Phase 0: 上限とヘルパ

1. `main.rs` の `#[tokio::main]` を `Builder::new_multi_thread().enable_all().max_blocking_threads(MAX_BLOCKING_THREADS)` に替える。`worker_threads` は指定せず、既定（論理 CPU 数）のままにする。`preload_blocking_http_client()` はランタイム進入後・`accept` 前の現在順を維持する。
2. `shared_job_runtime_handle()` の Builder にも同じ定数を付ける。ジョブと HTTP はプールが別なので、上限 16 がそれぞれに適用される。
3. HTTP ラッパ（名前は `run_blocking_http`）は `run_blocking_in_span` を呼び、`JoinError` のときプロセスを落とさず 500 を返す。成功時の値はそのまま返す。

### Phase 1: 起動時と、ワーカーを長く止める経路

起動バックフィル 3 本は `tokio::spawn` のまま（`run_http_server` は待たない）とし、中身だけ `run_blocking_in_span` に載せる。`AppState` は clone してクロージャへ move する。失敗は現行どおりログに留め、プロセスは落とさない。

次のハンドラは、関数内に `.await` が無い同期区間を **1 クロージャ**にまとめる。セッション解決がそのハンドラ内にある場合は同じクロージャに含める。Gateway / Presenter / Interactor はクロージャ内で構築する。

| ファイル | 理由 |
|---|---|
| `field_cultivation_climate.rs` | GCS と daemon |
| `masters_farm_temperature_chart.rs` | GCS。`MastersUserId` extractor 自体は Phase 2 |
| `entry_schedule.rs` | daemon |
| `cultivation_plans_mutations.rs` | daemon |
| `ai_api.rs` | daemon |
| `work_record_photos.rs` | GCS |
| `weather_reschedule_proposals.rs` | daemon |
| `masters_crop_task_schedule_blueprints.rs` | daemon |
| `work_records.rs` の作成・更新（`WorkRecordClimateSnapshotService` を組む経路） | スナップショットが GCS と daemon |
| `internal_farms.rs` | `weather_data` ストレージ（GCS）と fetch 開始 |
| `contact_messages.rs` の `create` | Turnstile の `join`（最大 10 秒）と SQLite |
| `routes.rs` の `api_v1_ready` | タイムアウト無し `UnixStream::connect` |
| `daemon_wakeup.rs` | 同上。`tokio::time::sleep` はワーカーに残し、`daemon_running()` の各回だけを `spawn_blocking` する |

`cultivation_plans.rs` の workbench 読込と `public_plans.rs` / `public_plan_save.rs` は DB のみなので Phase 2。ジョブから既に `run_blocking_in_span` されている `optimization_chain_run` と `farm_weather_fetch` の同期ステップには、HTTP 用の包みを重ねない。

### Phase 2: 残りの同期 DB と、`.await` の隙間

同期 DB に触れる残りの HTTP ハンドラ（Masters CRUD、計画参照、スケジュール、組織、アカウント、API キー、undo、圃場栽培、公開計画、workbench など）を同じラッパへ移す。加えて次を個別に包む。

- `MastersUserId::from_request_parts` の `resolve_masters_principal`（Cookie 解析はワーカーのまま）
- `masters_rate_limit::middleware` の同じ解決。`next.run` の前後を 1 つの `spawn_blocking` にまたがせない（`.await` をクロージャに入れられない）
- `auth.rs` の `.await` のあいだにある同期 SQLite（`process_google_callback` 以降）。OAuth の async HTTP はワーカーに残す
- `/cable` の `resolve_cable_session`、購読時の同期読み、`with_write`。ソケットの `select!` ループ自体は async のまま。1 回の同期処理が終わってから次の `.await` に戻る
- backdoor の同期 DB と `daemon_running`

extractor とハンドラで `spawn_blocking` が 2 回連続するのは受け入れる。Axum の extractor 境界を越えて 1 クロージャに融合しない。二重認証の削除は課題 05 の範囲である。

`/up`・`/health`・`api_v1_health`（DB 無し）・`security_headers`・fallback は包まない。

### Phase 3: 本課題ではやらない

- `execute_daemon_args` から `block_in_place` を外す。
- ジョブランタイムを HTTP ランタイムへ統合する。
- 読み取りプールサイズの変更。

---

## 6. TDD と検証

観測する振る舞いは「同じ HTTP 応答のまま、同期処理が HTTP ワーカーを占有しないこと」である。ハンドラごとの応答 JSON は既存テストが守る。新規テストは占有の有無とパニックの閉じ込めに限る。

1. **ヘルパの並行テスト（先に赤）**: `flavor = "multi_thread", worker_threads = 2` で、`run_blocking_http` 経由の 200ms スリープを 2 本同時に走らせ、同じランタイムに spawn した即時完了タスクが 50ms 未満で終わること。比較として、`spawn_blocking` 無しの `std::thread::sleep` をワーカー上で 2 本走らせると同じプローブが 150ms 以上かかることを、別テストで固定する（現状の失敗モードの記録。本番ルートは使わない）。
2. **パニック**: クロージャがパニックしたとき `JoinError` になり、プロセスは落ちず、HTTP ラッパが 500 になる。
3. **スパン**: クロージャ内で現在スパンが有効であること（`run_blocking_in_span` の契約。HTTP ラッパはそれを呼ぶだけなので二重実装しない）。
4. **daemon**: `spawn_blocking` の中から `execute_daemon_args` を呼んでもパニックせず、ソケット接続は 1 回のまま。既存の「ワーカー 2 本を daemon が飢餓させない」テストは残す（`block_in_place` を残すため）。
5. **回帰**: ハンドラを移したあとも、既存の `agrr-server` テストは `#[tokio::test]`（current_thread）のまま通る。`spawn_blocking` は current_thread ランタイムでも動作する。
6. **スイート**: `.cursor/skills/test-common/scripts/run-test-rust-domain.sh` → `scripts/run-rust-contract-tests.sh` → `.cursor/skills/test-common/scripts/run-test-frontend.sh`、その後 `test-slow-detection`。`crates/*` 変更後の Docker 確認の前に `.cursor/skills/dev-docker/scripts/rebuild-restart.sh`。

本番の P99 は本課題の完了条件にしない。未計測のまま数値目標を置かない。

---

## 7. 実装順

1. Phase 0 の定数・Runtime Builder・`run_blocking_http` と、節 6 の並行テスト・パニックテストを先に書く（テストが失敗してから実装）。
2. Phase 1 の起動バックフィル 3 箇所。続けて節 5 の表のハンドラを、ファイル単位でラッパへ移す。各ファイルの既存テストが緑になってから次へ進む。
3. Phase 2 をルート群ごとに同じやり方で移す。`/cable` と OAuth は `.await` の位置を崩さない。
4. ドメインテスト、R4 契約、フロントエンドテスト、遅延検知。Docker 再ビルド後に `/up` と `/api/v1/ready` の疎通を見る。

---

## 8. リスク

| # | 内容 | 対策 |
|---|---|---|
| R1 | クロージャは `'static + Send`。参照の Presenter を外に持ち出せない | 構築から `interactor.call` までをクロージャ内で終える。戻り値は `Send` な応答値だけ |
| R2 | クエリ単位の `spawn_blocking` は `thread_local` トランザクションを壊し、切替も増える | 1 ユースケース 1 回。extractor とハンドラの 2 回は境界が別なので許容し、それ以上は割らない |
| R3 | ジョブステップの内側でさらに `spawn_blocking` すると、上限 16 で外側が内側の枠を待って止まる | HTTP 入口と `JobStep::blocking` のどちら一方だけが包む。共有の同期関数は同期のまま |
| R4 | 上限 16 が短いバーストでキューを伸ばす | 失敗モードは `/up` を生かし、重い要求がキューで遅くなること。16 はプール 8 と最適化同時 5 を同時に載せる下限として置く。変更するときはこの文書の定数根拠を更新する |
| R5 | OAuth と `/cable` を関数ごと包むと `.await` できず、ソケットがブロッキングスレッドに固定される | `.await` の外側の同期区間だけを包む |
| R6 | スパンが `spawn_blocking` に自動では乗らない | 既存 `run_blocking_in_span` だけを使う |

---

## 9. 受け入れ条件

1. 起動バックフィル 3 本と、節 5 Phase 1 の表にあるハンドラ、および Phase 2 の同期 DB・Masters 認証・`/cable` の同期区間・OAuth の同期 DB が、HTTP ワーカー上で同期 I/O を実行しない。
2. `worker_threads(2)` で、ヘルパ経由の 200ms ブロック 2 本の最中に、同じランタイムのプローブタスクが 50ms 未満で完了するテストが緑である。
3. `spawn_blocking` 内のパニックがプロセスを落とさず、HTTP ラッパでは 500 になる。
4. リクエストスパンがオフロード先でも有効である。
5. `execute_daemon_args` を `spawn_blocking` 内から呼んでもパニックしない。`block_in_place` は残っている。
6. HTTP ランタイムとジョブランタイムの `max_blocking_threads` がどちらも `MAX_BLOCKING_THREADS`（16）である。
7. `run-test-rust-domain.sh` と `scripts/run-rust-contract-tests.sh` が緑である。

---

## 10. 関連課題

- **課題 01（完了）**: プールと `thread_local` スコープは確定済み。本課題はそのスレッド制約（1 ユースケース 1 スレッド）に従う。プールサイズは変えない。
- **課題 04（完了）**: ジョブの `spawn_blocking` と daemon の `block_in_place` は再利用する。ランタイム統合は本課題のあと、別判断にする。
- **課題 02（完了）**: GCS の待ち時間そのものは短縮済み。本課題は残った同期待ちをワーカーから外す。
- **課題 05**: Masters の二重認証と API キー検索は、オフロード後も 2 回の同期解決として残る。統合は 05 で行う。
