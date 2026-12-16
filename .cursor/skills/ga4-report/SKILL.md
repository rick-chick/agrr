---
name: ga4-report
description: >-
  Fetch GA4 tracker reports from BigQuery export tables (summary, pages, events, UX).
  Requires GA4-to-BigQuery link in the GCP project and user ADC with cloud-platform scope.
---

# GA4 レポート取得（BigQuery エクスポート）

本番フロントが GA4 に送っているイベントを、BigQuery の `analytics_*` データセットから集計して取得する。

## 前提

- `gcloud` と Node.js が利用できること。
- **ユーザー ADC**（`gcloud auth application-default login` で取得、`cloud-platform` スコープ。quota project は `agrr-475323`）で BigQuery を照会できること。
- **GOOGLE_APPLICATION_CREDENTIALS にサービスアカウントキーを設定したまま実行しないこと。** BigQuery で 403 になる。
- GCP プロジェクト `agrr-475323` で **BigQuery API** が有効であること。
- GA4 プロパティから BigQuery へのエクスポートリンクが作成済みで、`analytics_` で始まるデータセットが存在すること。

### GA 管理画面で BigQuery リンクを作成する（ユーザー作業）

1. Google Analytics の対象プロパティを開く。
2. **管理** > **プロダクトリンク（Product links）** > **BigQuery リンク** を開く。
3. **リンク作成** を選ぶ。
4. リンク先プロジェクトとして **agrr-475323** を選ぶ。
5. データセット名は既定（`analytics_` で始まる名前）のままにする。
6. 含めるデータは **日次** を有効にし、**ストリーミング（リアルタイム / intraday エクスポート）はオフ** で作成する。

データが見えるまでの目安: **intraday** テーブルはリンク後おおむね数時間以内、**日次**テーブルは翌日以降。

## 手順

リポジトリルートをカレントにして実行する。CLI の全オプションは次で確認する。

```bash
node .cursor/skills/ga4-report/scripts/ga4-report.mjs --help
```

1. 直近 28 日のサマリー（日次テーブル）を TSV で取得する。`--report`・`--days`・`--source` を省略したときの既定はそれぞれ `summary`・`28`・`daily`。

```bash
node .cursor/skills/ga4-report/scripts/ga4-report.mjs --report summary
```

2. レポート種別・期間・件数・ソースを切り替える。`--days` は 1–365、`--limit` は 1–1000。`--limit` 省略時は `pages` / `events` が 20、`ux` が 50（`summary` は件数上限なし）。

```bash
node .cursor/skills/ga4-report/scripts/ga4-report.mjs --report ux --days 7 --limit 100 --source daily
```

3. intraday テーブル（リンクでストリーミングを有効にした場合のみ）を使うときは `--source intraday` を付ける。

```bash
node .cursor/skills/ga4-report/scripts/ga4-report.mjs --report events --source intraday --days 1
```

4. GCP プロジェクトまたはデータセットを固定するときは `--project` または環境変数 `GA4_BQ_PROJECT`（未指定時 `agrr-475323`）、および `GA4_BQ_DATASET` または `--dataset` を指定する。データセット未指定時は `analytics_` データセットを自動選択する。

5. 解析済み JSON を stdout に出すときは `--json` を付ける（省略時は TSV）。

```bash
node .cursor/skills/ga4-report/scripts/ga4-report.mjs --report summary --json
```

6. 単体テストを実行する。

```bash
node --test .cursor/skills/ga4-report/scripts/ga4-report-lib.test.mjs
```

スコープ不足などで ADC 再設定が必要なときは、CLI の stderr 案内に従う（`gcloud auth application-default login` と `set-quota-project`）。