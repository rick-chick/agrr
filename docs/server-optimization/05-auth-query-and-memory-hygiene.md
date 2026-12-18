# 05: 認証クエリ最適化・二重認証解消・インメモリ Map のメモリリーク対策（元項目 #6）

- 状態: **実装済み**。API キー検索は `api_key_hash` の等値、Masters は 1 リクエストで解決 1 回、インメモリ Map は期限切れ・未使用を削除する。
- 対象: `crates/agrr-adapters-sqlite/src/shared/api_key_principal_gateway.rs`, `crates/agrr-server/src/masters_rate_limit.rs`, `crates/agrr-server/src/masters_auth.rs`, `crates/agrr-server/src/contact_message_rate_limit.rs`, `crates/agrr-server/src/farm_weather_fetch_locks.rs`, `crates/agrr-server/src/plan_task_schedule_regen_locks.rs`, `crates/agrr-server/src/cable.rs`
- 影響度: **低〜中（Low–Medium）**
- 非対象: `crates/agrr-domain` のトレイト変更、平文 API キー経路の削除、`prepare_cached`、`sessions` 行の掃除、`task_schedule_regen_tokens`（完了時に削除済み）

---

## 1. 概要

毎リクエストの認証パスと長時間稼働時のインメモリ状態に、次の 3 つがある。

1. API キー認証が、ユニークインデックス `users.api_key_hash` を使わず、インデックスのない `api_key_prefix` で検索している。
2. `/api/v1/masters/*` では、`masters_rate_limit::middleware` と `MastersUserId` が同じ `resolve_masters_principal` をそれぞれ `spawn_blocking` の中で実行する。
3. レートリミッター、ロックマップ、WebSocket チャネルの `HashMap` が期限切れ・未使用エントリを残す。

---

## 2. 現状（再確認済み）

課題 03 実装後のコードで取り直した。本番の `users` 行数とリクエスト頻度は未照会であり、本計画の完了条件にしない。

### 2.1 API キー検索とインデックスの不一致

| 項目 | 事実 | 根拠 |
|---|---|---|
| インデックス | `api_key_hash` の部分ユニークインデックスだけがある。`api_key_prefix` にインデックスはなく、平文 `api_key` のインデックスは V25 で落とされている | `crates/agrr-migrate/migrations/schema/V25__api_key_hash.sql:4-7` |
| ハッシュ検索 | `WHERE api_key_prefix = ?1 AND api_key_hash IS NOT NULL` で候補を取り、行ごとに `verify_api_key_hash` する | `crates/agrr-adapters-sqlite/src/shared/api_key_principal_gateway.rs:47-65` |
| ハッシュ方式 | ソルト無し SHA-256 hex。同じ入力から `api_key_hash` を計算して等値検索できる。`verify_api_key_hash` は内部でもう一度ハッシュしてから `ct_eq` する | `crates/agrr-adapters-sqlite/src/api_keys/api_key_storage.rs:14-28` |
| 平文経路 | ハッシュ経路が空なら `WHERE api_key = ?1` を実行し、一致時にその場でハッシュへ移行する | `api_key_principal_gateway.rs:67-91` |
| バックフィル | 起動時に `spawn_startup_backfill` で非同期実行。失敗は `warn` のみでプロセスは継続する。リクエストはバックフィル完了より先に届く | `crates/agrr-server/src/lib.rs:150-156`, `crates/agrr-server/src/api_key_hash_backfill.rs:8-17` |
| テスト DB | ゲートウェイ統合テストの `users` 定義に `index_users_on_api_key_hash` が無い。`EXPLAIN QUERY PLAN` のテストは無い | `crates/agrr-adapters-sqlite/src/api_keys/api_key_gateway_integration_test.rs:24-38` |

### 2.2 Masters API の二重認証

| 項目 | 事実 | 根拠 |
|---|---|---|
| 1 回目 | `masters_routes` の全 `/api/v1/masters/*` に付いたミドルウェアが、`run_blocking_http` の中で `resolve_masters_user_id` を呼ぶ | `masters_routes.rs:25-28`, `masters_rate_limit.rs:165-182` |
| 未認証の扱い | 解決失敗はミドルウェアでは捨て、ハンドラへ流す。レートリミットもしない | `masters_rate_limit.rs:181-182` |
| 2 回目 | ミドルウェアは結果を `Request` に残さない。`MastersUserId::from_request_parts` が別の `run_blocking_http_result` で再び `resolve_masters_principal` を呼ぶ | `masters_auth.rs:131-156` |
| 解決の中身 | API キーがあればキーゲートウェイだけ、無ければセッションクッキーだけ。両方は叩かない | `masters_api_credentials_resolve_interactor.rs:33-53` |
| 主体の型 | `SessionPrincipal` は `Clone`。スコープ判定は抽出器側の `enforce_api_key_scopes` で、ミドルウェアはユーザー ID しか使わない | `session_principal.rs:3`, `masters_auth.rs:111-128` |
| 課題 03 との境界 | 抽出器とハンドラ本体の `spawn_blocking` が連続するのは許容済み。認証の二度打ち削除は本課題 | `docs/server-optimization/03-async-blocking-offload.md` の Phase 2 と関連課題 |

### 2.3 掃除されないインメモリ `HashMap`

| 構造体 | 保持 | 状況 | 根拠 |
|---|---|---|---|
| `ContactMessageRateLimiter` | `HashMap<String, WindowEntry>`（キーは `contact_message_rate:{ip}`） | 期限切れキーを消さない。同一 IP の再訪時だけ窓をリセットする。時刻は `Instant::now()` 固定 | `contact_message_rate_limit.rs:64-104` |
| `MastersRateLimiter` | `HashMap<(i64, MastersRateLimitTier), WindowEntry>` | 同上。ティアは 4 種類。時刻は `Instant::now()` 固定 | `masters_rate_limit.rs:84-118` |
| `FarmWeatherFetchLocks` | `HashMap<i64, Arc<Mutex<()>>>` | `farm_id` を挿入したまま。マップロックを外してからファーム単位の `Mutex` を取る | `farm_weather_fetch_locks.rs:17-35` |
| `PlanTaskScheduleRegenLocks` | 同上（`plan_id`） | 同上 | `plan_task_schedule_regen_locks.rs:17-35` |
| `CableHub` | `plan_streams` / `farm_streams`（`tokio::sync::RwLock<HashMap<i64, broadcast::Sender<String>>>`） | `subscribe_*` で挿入するだけ。購読タスクは `abort` で止まり、`relay_handles` はソケット接続のローカルマップ | `cable.rs:55-85`, `404-407`, `634-636` |

対照: `PlanOptimizationChainLocks` は `HashSet` の try-acquire で、`Drop` 時に `plan_id` を消す（`plan_optimization_chain_locks.rs:12-16`）。待ち行列用の `Mutex` ではない。

`task_schedule_regen_tokens` は世代が一致した完了時に `remove` する（`task_schedule_generation.rs:114-121`）。本課題の対象にしない。

Tokio は 1.52.3。`tokio::sync::RwLock::try_write` と `broadcast::Sender::receiver_count` はこの版にある。

---

## 3. 影響

1. `api_key_prefix` 検索は `users` の増加とともにフルスキャンになる。誤った API キーは、そのスキャンのあと平文列のフルスキャンが続く。正しいハッシュ済みキーは平文スキャンに進まない。
2. Masters の 1 リクエストは、認証解決のための `spawn_blocking` と SQLite クエリが成功時も 401 時も 2 回走る。未認証の探査は後者である。
3. Cloud Run は `--max-instances 1` で、アクセスが続く間インスタンスが残る。`ContactMessageRateLimiter` は匿名の送信元 IP をキーにするため、窓の内側に収まるユニーク IP の数だけマップが増える。ロックマップと `CableHub` は、処理済みの `farm_id` / `plan_id` を残す。

---

## 4. 役割協議

| 役割 | 見ているもの | 主張 |
|---|---|---|
| SQLite | V25 の部分ユニークインデックス、プール再利用後の `prepare`、非同期バックフィル | 検索は計算済み `api_key_hash` の等値 1 件にする。平文経路は残す。バックフィル完了前と失敗後に平文行があり、ここを外すと既存の遅延移行が消える。`prepare_cached` はインデックス直引きのあとの準備コストであり、本課題の観測対象（プランと呼び出し回数）に入らない |
| 認証 | ミドルウェアと抽出器の二度の `resolve_masters_principal`、スコープ判定、課題 03 の境界 | 同一リクエストの解決結果を extensions に置く。成功も失敗も置く。失敗を置かないと、探査リクエストの 2 回目が残る。ミドルウェアは今どおり 401 を返さない。スコープ不足の 403 は抽出器のまま。extension が無い呼び出しは、今と同じ解決を 1 回行う |
| メモリ | 5 つのマップ、ロック順、`abort` がループ後のコードを実行しないこと、ライブ窓の削除は制限のリセットになること | 期限切れだけを消す。接触制限の上限超過で生きている窓を捨てない。捨てるとその IP のカウントが戻る。上限に達した未知 IP は挿入せず `RateLimited` にする。ロック掃除はファーム／プランの `Mutex` を放してからマップロックを取る。`CableHub` の掃除は write ロックの中で行い、`abort` でも動く `Drop` に置く |
| テスト | 0.5 秒超の遅延検知、既存の `PANIC_MASTERS_BLOCKING`、R4 の 401/403、統合テストにインデックスが無いこと | 窓の経過は `Instant` を渡して観測する。スリープで窓をまたがない。RED は `EXPLAIN` が `SCAN` であること。呼び出し回数は解決関数のテスト用カウンタで見る。10000 件を積むテストは、上限そのものを小さい値で渡せる内部関数に対して行う |

### 4.1 採用

- API キーのハッシュ検索は `WHERE api_key_hash = ?1`。取得した 1 行は今の `verify_api_key_hash` に通す。
- 平文 `WHERE api_key = ?1` と、一致時のその場移行は維持する。
- ミドルウェアが `MastersAuthResolution`（解決済み主体、または拒否）を `parts.extensions` に入れてから `next.run` する。抽出器はそれがあれば DB と `spawn_blocking` を使わない。
- 接触レート制限は、期限切れ掃除に加えてマップ件数の上限を持つ。マスター側は期限切れ掃除だけで、件数上限は置かない。
- ロック 2 種は、処理終了（パニックを含む）後に他の保持者がいなければマップから消す。
- `CableHub` は `receiver_count() == 0` の送信側だけを、write ロックを持った状態で消す。
- ドメインのゲートウェイトレイト、ミドルウェアの「未認証はハンドラへ流す」契約、429 の判定式は変えない。

### 4.2 不採用

- 平文列へのインデックス再作成、平文経路の削除、バックフィル完了フラグ。
- 認証クエリだけの `prepare_cached`。課題 01 が残した候補だが、本課題の完了条件にしない。
- ミドルウェアが 401 を返すこと。抽出器とハンドラの `spawn_blocking` を 1 つのクロージャに融合すること（課題 03 で不採用）。
- 定期タスクや `tokio::time::interval` による掃除。
- 生きているレート制限窓の追い出し（最古削除を含む）。マスター側のハード上限。
- `PlanOptimizationChainLocks` の `HashSet` 方式を、待ち行列の `Mutex` マップへコピーすること。
- ロック 2 ファイルを共通ジェネリクスへ抽出すること。手順は同じだが、ファイル分割は現状のままにする。
- `sessions` テーブルの期限切れ行削除。`task_schedule_regen_tokens` の追加変更。

---

## 5. 合意した対応

`crates/agrr-domain` は変更しない。最適化は SQLite アダプタと `agrr-server` に閉じる。

### 5.1 API キー検索

`api_key_principal_gateway.rs` のハッシュ経路だけを変える。

1. `hash_api_key(api_key)` を先に計算する。
2. 検索文は定数 1 つにし、`prepare` とテストの `EXPLAIN` が同じ文字列を使う。`SELECT` 列は現行のまま、`WHERE` は `api_key_hash = ?1` だけにする。`api_key_prefix` は絞り込みに使わない。
3. 返った行の `api_key_hash` を `verify_api_key_hash` に渡す。不一致なら主体にしない（ユニークインデックス上は通常起きない）。
4. この経路が主体を返したら、今どおり平文検索へ進まない。空のときだけ現行の平文検索と移行を行う。

部分インデックスの条件 `api_key_hash IS NOT NULL` は、非 NULL への等値で満たされる。マイグレーションは追加しない。

### 5.2 Masters の解決結果をリクエストに残す

`masters_auth.rs` に次の型を置く。

- `MastersAuthResolution::Principal(SessionPrincipal)`
- `MastersAuthResolution::Denied`

ミドルウェアは今の `run_blocking_http` を 1 回だけ使う。クロージャは `resolve_masters_principal` の結果を返す。`parts` はクロージャに move しない。戻ったあとで extensions に入れる。

- `Ok(principal)`: その `id` で `masters_rate_limit.check` する。`Principal` を extensions に入れる。429 のときは `next.run` しない。
- `Err`: `Denied` を extensions に入れ、レートリミットせず `next.run` する。応答の 401 は抽出器が返す。

`MastersUserId::from_request_parts` は extensions を先に見る。

- `Principal`: `enforce_api_key_scopes` だけ行い、`MastersUserId` を返す。`spawn_blocking` しない。
- `Denied`: 現行の 401 ボディを返す。`spawn_blocking` しない。
- 無し: 現行どおり `run_blocking_http_result` の中で `resolve_masters_principal` とスコープ判定を行う。

分類対象外（`classify_masters_request` が `None`）のときは、今どおり解決せず extensions も置かない。

### 5.3 レートリミッター

時刻は呼び出し側から渡す。公開の `track_ip` / `check` は `Instant::now()` を渡す。判定式（接触は `count > limit`、マスターは `count >= limit` で拒否）と、窓 60 秒・環境変数の意味は維持する。`limit == 0` の接触側早期 return も維持する。

掃除は、その呼び出しが既に持っている `Mutex` の中で、処理の前に行う。期限切れとは `now.duration_since(window_start) >= window` である。

| マップ | 掃除 | 上限 |
|---|---|---|
| `MastersRateLimiter` | `check` のたび | 無し。キーはユーザー ID × 4 ティアで、期限切れは毎回消える |
| `ContactMessageRateLimiter` | `buckets.len() >= 1024` のとき | 掃除後に 10000 件で、未知 IP は挿入せず `RateLimited`。既知 IP は窓の更新を続ける |

定数は各ファイルのプライベート定数にする。接触側のアルゴリズム本体は上限値を引数に取り、公開メソッドが 1024 と 10000 を渡す。テストはその関数に小さい上限を渡す。

定期タスクは置かない。

### 5.4 ロックマップ

`FarmWeatherFetchLocks` と `PlanTaskScheduleRegenLocks` で同じ手順にする。共通型は作らない。

1. 今どおり、マップロックの中で `Arc<Mutex<()>>` を clone し、マップロックを放してからその `Mutex` を取る。
2. `step` の前後を RAII にする。`Drop` は、パー ID の `MutexGuard` が先に落ちたあとでマップロックを取る。宣言順でガードが先に落ちるようにする。マップロックを持ったままパー ID の `Mutex` を待たない。逆もしない。
3. マップロックを持った状態で、仕上げ側の `Arc` がマップ内の 1 本と自分の 1 本だけ（`Arc::strong_count == 2`）なら `remove` する。待ち手は clone を持っているので 3 以上になり、消さない。
4. 仕上げ側は判定前に追加の clone を持たない。`Drop` 内でマップロックが poison ならエントリを残し、`Drop` から panic しない。

`step` が panic しても `Drop` が同じ判定をする。直列化の意味（同一 ID は同時に `step` へ入らない、別 ID は並行）は維持する。

### 5.5 `CableHub`

`subscribe_plan` / `subscribe_farm` は、write ロックを持ったまま次を行う。

1. `receiver_count() == 0` の送信側を `retain` で除く。
2. 対象 ID の送信側を作り、`subscribe()` してから write ロックを放す。新しい `Receiver` はロック解放前に存在する。

購読リレーは `Receiver` を持つガードの中で回す。`abort` はループの続きを実行しないので、掃除は `Drop` に置く。`Drop` では `Receiver` を先に落とし、その後 `try_write` で当該 ID を、`receiver_count() == 0` のときだけ消す。`try_write` が取れなければ `Handle::try_current()` で 1 タスクを spawn し、write ロックの下で同じ条件を再確認して消す。ランタイムが無ければそのエントリは残る。次の `subscribe_*` の retain が同じ条件で回収する。

`broadcast_plan` / `broadcast_farm` の `try_read` は維持する。write ロック中の broadcast が 1 件飛ばれるのは、現行の `subscribe_*` が write ロックを持つ間と同じである。

---

## 6. TDD と検証

失敗テストを先に置き、実装で緑にする。窓のテストに `thread::sleep` で 60 秒を待たせない。

1. **ハッシュ検索（RED はプラン）**: テスト DB に V25 と同じ `CREATE UNIQUE INDEX "index_users_on_api_key_hash" ON users (api_key_hash) WHERE api_key_hash IS NOT NULL` を作る。ゲートウェイが使う検索文定数を `EXPLAIN QUERY PLAN` し、結果に `index_users_on_api_key_hash` が含まれること。現行文は `SCAN` になり失敗する。あわせて、先頭 8 文字が同じで全体が違う 2 キーが各自のユーザーに解決すること、誤キーが `None` であること、平文だけのキーが解決されハッシュへ移行することを維持する（既存の `api_key_gateway_integration_test.rs`）。
2. **Masters の一度だけ**: `resolve_masters_principal` に、既存の `PANIC_MASTERS_BLOCKING` と同種のテスト用カウンタを置く。release ビルドには残さない。
   - extensions に `Principal` を置いた `from_request_parts` はカウンタを増やさず、その ID を返す。スコープが書き込み不足なら 403 で、カウンタは増えない。
   - `Denied` なら 401 で、カウンタは増えない。
   - extension が無ければカウンタが 1 増える（現行の単独動作）。
   - ミドルウェア付きの 1 リクエスト（認証成功、および資格情報なしの 401）ではカウンタが 1 である。429 は既存の `check` テストと、ミドルウェアが拒否を返したあとにハンドラへ進まないことで見る。
   - R4 の API キー認証と `masters:read` の GET 200 / POST 403（`contracts.rs` の `masters_api_key_read_scope_allows_get_and_denies_post`）は契約のままにする。
3. **マップの有界性**:
   - マスター: `check_at` で窓を過ぎたエントリが、次の `check` 後に残っていないこと。窓の内側では既存の拒否回数のままであること。
   - 接触: 窓を過ぎた IP が、次の追跡でマップから消えること。上限 2 の内部関数では、3 つ目の未知 IP が `RateLimited` になり件数は 2 のままであること。既に入っている IP は上限時もカウントが進むこと。
   - ロック: `with_farm_lock` / `with_plan_lock` が戻ったあとマップが空であること。`step` が panic したあとも空であること。待っているスレッドがいる間は 1 件のままで、既存の「同一 ID は直列、別 ID は並行」が緑のままであること。
   - `CableHub`: `Receiver` をすべて落として掃除したあと `plan_streams` / `farm_streams` から消えること。片方を残している間は消えないこと。`subscribe` が write ロック内で `subscribe()` する前に、count 0 の古い送信側を消すこと。

回帰は `run-test-rust-domain.sh`、次に `scripts/run-rust-contract-tests.sh`、その後 `test-slow-detection`。`crates/*` を変えたあとの Docker 確認の前に `.cursor/skills/dev-docker/scripts/rebuild-restart.sh`。

---

## 7. 実装順

1. ハッシュ検索の `EXPLAIN` テストを赤にしてから、`WHERE api_key_hash = ?1` にする。平文テストは緑のまま進める。
2. Masters のカウンタテストを赤にしてから、extensions の受け渡しを入れる。401 / 403 / 429 の既存テストを緑のままにする。
3. 二つのレートリミッターへ、注入時刻と期限切れ掃除（接触側は上限も）を入れる。
4. 二つのロックマップの `Drop` 掃除、続けて `CableHub` の write ロック内掃除と `Drop`。
5. ドメインテスト、R4 契約、遅延検知。Docker 再ビルド後に Masters の認証付きリクエストと未認証リクエストのステータスを見る。

---

## 8. リスク

| # | 内容 | 対策 |
|---|---|---|
| R1 | パー ID の `Mutex` を持ったままマップロックを取ると、取得側（マップ → パー ID）と逆順になりデッドロックする | 掃除はパー ID のガードを落としてからマップロックを取る。待ち手は `Arc` を保持しているので `strong_count >= 3` で削除されない |
| R2 | `CableHub` の掃除と新規購読が別チャネルに分かれる | 新規 `subscribe()` は write ロックを放す前に終わらせる。遅延掃除も write ロック下で `receiver_count() == 0` を見てから消す |
| R3 | ミドルウェアが拒否を記憶すると、抽出器が別結果になる | 記憶するのは同じ `resolve_masters_principal` の結果だけである。extension が無い経路は解決を省略しない。スコープ判定はキャッシュ後も抽出器が行う |
| R4 | 接触上限で、窓内 10000 IP を超えた未知 IP が 429 になる | 挿入しないことでカウントのリセットを避ける。既知 IP の窓は維持する。10000 は匿名エンドポイントのメモリ上限であり、通常の単一 IP 再送の制限値は変えない |
| R5 | 平文行が残っている間、ハッシュ未ヒットは平文列のフルスキャンのまま | 本課題では残す。削除はバックフィルが同期的に成功し、平文行が無いことを確認した別課題にする |
| R6 | `broadcast` の `try_read` が掃除の write ロックと重なり、1 メッセージを送らない | 現行の購読処理が write ロックを持つ間と同じ。broadcast を write ロック待ちにしない |

---

## 9. 受け入れ条件

1. API キーのハッシュ検索文を `EXPLAIN QUERY PLAN` すると `index_users_on_api_key_hash` を使う。正しいキー、誤ったキー、平文キーの移行は今と同じ結果である。
2. ミドルウェアを通る `/api/v1/masters/*` の 1 リクエストで `resolve_masters_principal` は 1 回である。401 / 403 / 429 の既存契約は変わらない。extension が無い `MastersUserId` は自分で 1 回解決する。
3. 接触制限、マスター制限、二つのロックマップ、`CableHub` の二つのストリームマップが、期限切れまたは利用終了のあと件数を増やし続けないことがユニットテストで分かる。同一ロック ID の直列化は維持される。
4. `run-test-rust-domain.sh` と `scripts/run-rust-contract-tests.sh` が緑で、遅延検知が 0.5 秒超を出さない。

---

## 10. 関連課題

- **課題 01（完了）**: 接続は再利用されている。本課題は認証文のプランを直す。`prepare_cached` は完了条件にしない。
- **課題 03（完了）**: 認証解決はすでに `spawn_blocking` 上にある。本課題はその回数をリクエストあたり 1 回にする。抽出器とハンドラ本体の分離は維持する。
- 独立して着手できる。プール化済みの接続の上で、インデックス直引きと解決 1 回が重なる。
