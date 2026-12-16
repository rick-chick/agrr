const TOKYO = 'Asia/Tokyo';

export const REPORTS = {
  summary: {},
  pages: { defaultLimit: 20 },
  events: { defaultLimit: 20 },
  ux: { defaultLimit: 50 },
};

export function formatTokyoYmd(date) {
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: TOKYO,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).formatToParts(date);
  const y = parts.find((p) => p.type === 'year').value;
  const m = parts.find((p) => p.type === 'month').value;
  const d = parts.find((p) => p.type === 'day').value;
  return `${y}${m}${d}`;
}

export function ymdAddDays(ymd, delta) {
  const y = Number(ymd.slice(0, 4));
  const m = Number(ymd.slice(4, 6));
  const d = Number(ymd.slice(6, 8));
  const dt = new Date(Date.UTC(y, m - 1, d));
  dt.setUTCDate(dt.getUTCDate() + delta);
  const yy = dt.getUTCFullYear();
  const mm = String(dt.getUTCMonth() + 1).padStart(2, '0');
  const dd = String(dt.getUTCDate()).padStart(2, '0');
  return `${yy}${mm}${dd}`;
}

export function dateRangeYmds({ days, now = new Date(), source = 'daily' }) {
  assertIntegerInRange('days', days, 1, 365);
  if (source !== 'daily' && source !== 'intraday') {
    throw new Error(`unknown source: ${source}`);
  }
  const endPlain = ymdAddDays(formatTokyoYmd(now), -1);
  const startPlain = ymdAddDays(endPlain, -(days - 1));
  if (source === 'intraday') {
    return {
      startYmd: `intraday_${startPlain}`,
      endYmd: `intraday_${endPlain}`,
    };
  }
  return { startYmd: startPlain, endYmd: endPlain };
}

function assertIntegerInRange(name, value, min, max) {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(`${name} must be an integer between ${min} and ${max}`);
  }
}

function tableRef(datasetRef, source) {
  const [project, dataset] = datasetRef.split('.');
  if (!project || !dataset) {
    throw new Error(`datasetRef must be project.dataset, got: ${datasetRef}`);
  }
  const tableWildcard = source === 'intraday' ? 'events_intraday_*' : 'events_*';
  return `\`${project}.${dataset}.${tableWildcard}\``;
}

function suffixClause({ startYmd, endYmd }) {
  return `_TABLE_SUFFIX BETWEEN '${startYmd}' AND '${endYmd}'`;
}

const PAGE_PATH_EXPR =
  "(SELECT value.string_value FROM UNNEST(event_params) WHERE key = 'page_path')";
const GA_SESSION_EXPR =
  "(SELECT value.int_value FROM UNNEST(event_params) WHERE key = 'ga_session_id')";

function paramString(key) {
  return `(SELECT value.string_value FROM UNNEST(event_params) WHERE key = '${key}')`;
}

export function buildBigQuerySql({
  report,
  datasetRef,
  days,
  limit,
  source = 'daily',
  now = new Date(),
}) {
  if (!REPORTS[report]) {
    throw new Error(`unknown report: ${report}`);
  }
  if (source !== 'daily' && source !== 'intraday') {
    throw new Error(`unknown source: ${source}`);
  }
  assertIntegerInRange('days', days, 1, 365);
  let resolvedLimit;
  if (report === 'summary') {
    if (limit !== undefined) {
      assertIntegerInRange('limit', limit, 1, 1000);
    }
  } else {
    resolvedLimit = limit === undefined ? REPORTS[report].defaultLimit : limit;
    assertIntegerInRange('limit', resolvedLimit, 1, 1000);
  }

  const range = dateRangeYmds({ days, now, source });
  const from = tableRef(datasetRef, source);
  const whereSuffix = suffixClause(range);

  if (report === 'summary') {
    return `SELECT
  COUNT(DISTINCT user_pseudo_id) AS activeUsers,
  COUNT(DISTINCT CONCAT(stream_id, '-', CAST(${GA_SESSION_EXPR} AS STRING))) AS sessions,
  COUNTIF(event_name = 'page_view') AS pageViews,
  COUNT(*) AS events
FROM ${from}
WHERE ${whereSuffix}`;
  }

  if (report === 'pages') {
    return `SELECT
  ${PAGE_PATH_EXPR} AS page_path,
  COUNTIF(event_name = 'page_view') AS pageViews,
  COUNT(DISTINCT user_pseudo_id) AS activeUsers
FROM ${from}
WHERE ${whereSuffix}
  AND event_name = 'page_view'
GROUP BY page_path
ORDER BY pageViews DESC
LIMIT ${resolvedLimit}`;
  }

  if (report === 'events') {
    return `SELECT
  event_name,
  COUNT(*) AS eventCount,
  COUNT(DISTINCT user_pseudo_id) AS activeUsers
FROM ${from}
WHERE ${whereSuffix}
GROUP BY event_name
ORDER BY eventCount DESC
LIMIT ${resolvedLimit}`;
  }

  if (report === 'ux') {
    return `SELECT
  event_name,
  ${paramString('phase')} AS phase,
  ${paramString('flow')} AS flow,
  ${paramString('job_scenario')} AS job_scenario,
  ${paramString('failure_category')} AS failure_category,
  COUNT(*) AS eventCount,
  COUNT(DISTINCT user_pseudo_id) AS activeUsers
FROM ${from}
WHERE ${whereSuffix}
  AND event_name IN ('ux_optimization_lifecycle', 'ux_recovery_action')
GROUP BY event_name, phase, flow, job_scenario, failure_category
ORDER BY eventCount DESC
LIMIT ${resolvedLimit}`;
  }

  throw new Error(`unknown report: ${report}`);
}

export function parseBigQueryResponse(response) {
  const headers = (response.schema?.fields ?? []).map((f) => f.name);
  const rows = (response.rows ?? []).map((row) => {
    const record = {};
    (row.f ?? []).forEach((cell, i) => {
      record[headers[i]] = cell.v ?? null;
    });
    return record;
  });
  return { headers, rows };
}

export function formatSimpleTable(parsed) {
  const lines = [parsed.headers.join('\t')];
  for (const row of parsed.rows) {
    const cells = parsed.headers.map((h) => {
      const v = row[h];
      return v === null || v === undefined ? '' : String(v);
    });
    lines.push(cells.join('\t'));
  }
  return `${lines.join('\n')}\n`;
}

export function selectAnalyticsDataset(datasets, preferred) {
  const analytics = (datasets ?? [])
    .map((d) => d.datasetReference?.datasetId)
    .filter((id) => typeof id === 'string' && id.startsWith('analytics_'));

  if (preferred) {
    if (!analytics.includes(preferred)) {
      throw new Error(`dataset not found: ${preferred}`);
    }
    return preferred;
  }

  if (analytics.length === 0) {
    throw new Error(
      'No analytics_* dataset in BigQuery. GA 管理画面で BigQuery リンクを作成してください。',
    );
  }
  if (analytics.length > 1) {
    throw new Error(
      `複数の analytics_* データセットがあります。--dataset で指定してください: ${analytics.join(', ')}`,
    );
  }
  return analytics[0];
}

export function buildQueryRequestBody(sql) {
  return {
    query: sql,
    useLegacySql: false,
    timeoutMs: 120000,
  };
}

export const ADC_RELOGIN_GUIDANCE = [
  'gcloud auth application-default login --scopes=https://www.googleapis.com/auth/cloud-platform',
  'gcloud auth application-default set-quota-project agrr-475323',
].join('\n');

export function isGcloudUnsupportedPrintAccessTokenScopesFlag(err) {
  const text = [err?.stderr, err?.message, String(err ?? '')]
    .filter(Boolean)
    .join('\n');
  return /unrecognized arguments:\s*--scopes/i.test(text);
}

export const BQ_LINK_GUIDANCE =
  'GA 管理画面で BigQuery リンクを作成し、データが入るまで待ってから再実行してください。';

export const SA_KEY_GUIDANCE =
  'Owner 権限のあるユーザー ADC で実行してください。GOOGLE_APPLICATION_CREDENTIALS にサービスアカウントキーを設定したまま実行しないでください（BigQuery 403 の原因になります）。';

export function isMissingTableError(bodyText) {
  const t = bodyText ?? '';
  return (
    t.includes('Not found: Table') ||
    t.includes('was not found') ||
    t.includes('Not found: Dataset')
  );
}

export function formatBigQueryCliError(err) {
  const status = err.status;
  const bodyText = err.bodyText ?? err.message ?? '';

  if (status === 403) {
    return `${SA_KEY_GUIDANCE}\n${bodyText}`;
  }

  if (
    bodyText.includes('BigQuery リンク') ||
    bodyText.includes('analytics_*') ||
    isMissingTableError(bodyText)
  ) {
    return `${bodyText}\n${BQ_LINK_GUIDANCE}`;
  }

  return bodyText;
}

export function parseOptionalInt(value, label) {
  if (value === undefined) {
    return undefined;
  }
  const n = Number(value);
  if (!Number.isInteger(n)) {
    throw new Error(`${label} must be an integer`);
  }
  return n;
}

export function createApiError(status, bodyText) {
  const err = new Error(bodyText);
  err.status = status;
  err.bodyText = bodyText;
  return err;
}

export function joinBigQueryJobErrorMessages(errors) {
  return (errors ?? []).map((e) => e.message).join('; ');
}

export function createBigQueryJobError(errors) {
  const msg = joinBigQueryJobErrorMessages(errors);
  const err = new Error(msg);
  err.bodyText = msg;
  return err;
}

export function buildBigQueryPollUrl(baseUrl, jobReference, maxResults) {
  const jobId = jobReference?.jobId;
  const location = encodeURIComponent(jobReference?.location ?? 'US');
  return `${baseUrl}/${jobId}?location=${location}&maxResults=${maxResults}`;
}

export function buildListDatasetsUrl(project, pageToken) {
  const url = new URL(`https://bigquery.googleapis.com/bigquery/v2/projects/${project}/datasets`);
  if (pageToken) {
    url.searchParams.set('pageToken', pageToken);
  }
  return url.toString();
}

export function buildBigQueryQueriesBaseUrl(project) {
  return `https://bigquery.googleapis.com/bigquery/v2/projects/${project}/queries`;
}

export function resolveGa4BqProject(cliProject, envGa4BqProject, defaultProject) {
  return cliProject ?? envGa4BqProject ?? defaultProject;
}

export function resolveGa4BqDataset(cliDataset, envGa4BqDataset) {
  return cliDataset ?? envGa4BqDataset;
}

export function shouldBreakPollWithoutJobId(jobComplete, jobReference) {
  return !jobComplete && !jobReference?.jobId;
}