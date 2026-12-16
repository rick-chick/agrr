import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  REPORTS,
  formatTokyoYmd,
  ymdAddDays,
  dateRangeYmds,
  buildBigQuerySql,
  parseBigQueryResponse,
  formatSimpleTable,
  selectAnalyticsDataset,
  buildQueryRequestBody,
  isMissingTableError,
  formatBigQueryCliError,
  parseOptionalInt,
  createApiError,
  createBigQueryJobError,
  joinBigQueryJobErrorMessages,
  buildBigQueryPollUrl,
  buildListDatasetsUrl,
  buildBigQueryQueriesBaseUrl,
  resolveGa4BqProject,
  resolveGa4BqDataset,
  shouldBreakPollWithoutJobId,
  BQ_LINK_GUIDANCE,
  SA_KEY_GUIDANCE,
  isGcloudUnsupportedPrintAccessTokenScopesFlag,
} from './ga4-report-lib.mjs';

const DATASET_REF = 'agrr-475323.analytics_123456789';
const FIXED_NOW = new Date('2026-12-17T00:30:00+09:00');

test('REPORTS exposes summary, pages, events, ux', () => {
  assert.deepEqual(Object.keys(REPORTS).sort(), ['events', 'pages', 'summary', 'ux']);
  assert.equal(REPORTS.ux.defaultLimit, 50);
  assert.equal(REPORTS.pages.defaultLimit, 20);
});

test('formatTokyoYmd uses Asia/Tokyo calendar date', () => {
  assert.equal(formatTokyoYmd(new Date('2026-12-16T16:00:00Z')), '20261217');
  assert.equal(formatTokyoYmd(new Date('2026-12-16T14:59:59Z')), '20261216');
});

test('ymdAddDays handles month boundaries', () => {
  assert.equal(ymdAddDays('20260301', -1), '20260228');
  assert.equal(ymdAddDays('20240229', 1), '20240301');
  assert.equal(ymdAddDays('20261210', 6), '20261216');
});

test('dateRangeYmds daily ends yesterday in Tokyo', () => {
  const { startYmd, endYmd } = dateRangeYmds({ days: 7, now: FIXED_NOW, source: 'daily' });
  assert.equal(endYmd, '20261216');
  assert.equal(startYmd, '20261210');
});

test('dateRangeYmds intraday prefixes suffix boundaries', () => {
  const { startYmd, endYmd } = dateRangeYmds({ days: 3, now: FIXED_NOW, source: 'intraday' });
  assert.equal(endYmd, 'intraday_20261216');
  assert.equal(startYmd, 'intraday_20261214');
});

test('dateRangeYmds throws on unknown source', () => {
  assert.throws(
    () => dateRangeYmds({ days: 7, now: FIXED_NOW, source: 'hourly' }),
    /source/i,
  );
});

test('buildBigQuerySql summary daily table and suffix', () => {
  const sql = buildBigQuerySql({
    report: 'summary',
    datasetRef: DATASET_REF,
    days: 7,
    source: 'daily',
    now: FIXED_NOW,
  });
  assert.match(sql, /`agrr-475323\.analytics_123456789\.events_\*`/);
  assert.match(sql, /_TABLE_SUFFIX BETWEEN '20261210' AND '20261216'/);
  assert.match(sql, /COUNT\(DISTINCT user_pseudo_id\) AS activeUsers/);
  assert.match(sql, /COUNTIF\(event_name = 'page_view'\) AS pageViews/);
  assert.doesNotMatch(sql, /GROUP BY/);
});

test('buildBigQuerySql pages filters page_view and groups by page_path', () => {
  const sql = buildBigQuerySql({
    report: 'pages',
    datasetRef: DATASET_REF,
    days: 7,
    limit: 15,
    source: 'daily',
    now: FIXED_NOW,
  });
  assert.match(sql, /event_name = 'page_view'/);
  assert.match(sql, /key = 'page_path'/);
  assert.match(sql, /GROUP BY page_path/);
  assert.match(sql, /ORDER BY pageViews DESC/);
  assert.match(sql, /LIMIT 15/);
});

test('buildBigQuerySql events groups by event_name with default limit', () => {
  const sql = buildBigQuerySql({
    report: 'events',
    datasetRef: DATASET_REF,
    days: 7,
    source: 'daily',
    now: FIXED_NOW,
  });
  assert.match(sql, /GROUP BY event_name/);
  assert.match(sql, /LIMIT 20/);
});

test('buildBigQuerySql ux filters and groups ux dimensions', () => {
  const sql = buildBigQuerySql({
    report: 'ux',
    datasetRef: DATASET_REF,
    days: 7,
    source: 'daily',
    now: FIXED_NOW,
  });
  assert.match(
    sql,
    /event_name IN \('ux_optimization_lifecycle', 'ux_recovery_action'\)/,
  );
  assert.match(sql, /key = 'phase'/);
  assert.match(sql, /key = 'flow'/);
  assert.match(sql, /key = 'job_scenario'/);
  assert.match(sql, /key = 'failure_category'/);
  assert.match(sql, /LIMIT 50/);
});

test('buildBigQuerySql intraday uses events_intraday table', () => {
  const sql = buildBigQuerySql({
    report: 'summary',
    datasetRef: DATASET_REF,
    days: 2,
    source: 'intraday',
    now: FIXED_NOW,
  });
  assert.match(sql, /\.events_intraday_\*`/);
  assert.match(sql, /_TABLE_SUFFIX BETWEEN 'intraday_20261215' AND 'intraday_20261216'/);
});

test('buildBigQuerySql throws when REPORTS entry has no SQL branch', () => {
  const key = '__unknown__';
  REPORTS[key] = { defaultLimit: 20 };
  try {
    assert.throws(
      () =>
        buildBigQuerySql({
          report: key,
          datasetRef: DATASET_REF,
          days: 7,
        }),
      /report/i,
    );
  } finally {
    delete REPORTS[key];
  }
});

test('buildBigQuerySql throws on invalid params', () => {
  assert.throws(() => buildBigQuerySql({ report: 'nope', datasetRef: DATASET_REF, days: 7 }), /report/i);
  assert.throws(
    () =>
      buildBigQuerySql({
        report: 'summary',
        datasetRef: DATASET_REF,
        days: 0,
        source: 'daily',
      }),
    /days/i,
  );
  assert.throws(
    () =>
      buildBigQuerySql({
        report: 'pages',
        datasetRef: DATASET_REF,
        days: 7,
        limit: 1001,
        source: 'daily',
      }),
    /limit/i,
  );
  assert.throws(
    () =>
      buildBigQuerySql({
        report: 'summary',
        datasetRef: DATASET_REF,
        days: 7,
        source: 'hourly',
      }),
    /source/i,
  );
});

test('buildBigQuerySql throws on invalid datasetRef', () => {
  const validBase = {
    report: 'summary',
    days: 7,
    source: 'daily',
    now: FIXED_NOW,
  };
  assert.throws(
    () => buildBigQuerySql({ ...validBase, datasetRef: '' }),
    /datasetRef must be project\.dataset/,
  );
  assert.throws(
    () => buildBigQuerySql({ ...validBase, datasetRef: 'no-dot-project-dataset' }),
    /datasetRef must be project\.dataset/,
  );
  assert.throws(
    () => buildBigQuerySql({ ...validBase, datasetRef: 'my-project.' }),
    /datasetRef must be project\.dataset/,
  );
});

test('parseBigQueryResponse zips schema and row values', () => {
  const parsed = parseBigQueryResponse({
    schema: { fields: [{ name: 'activeUsers' }, { name: 'events' }] },
    rows: [{ f: [{ v: '10' }, { v: '99' }] }],
  });
  assert.deepEqual(parsed.headers, ['activeUsers', 'events']);
  assert.deepEqual(parsed.rows, [{ activeUsers: '10', events: '99' }]);
});

test('parseBigQueryResponse null values and empty rows', () => {
  const parsed = parseBigQueryResponse({
    schema: { fields: [{ name: 'x' }] },
    rows: [{ f: [{ v: null }] }],
  });
  assert.equal(parsed.rows[0].x, null);
  assert.deepEqual(parseBigQueryResponse({ schema: { fields: [] } }).rows, []);
});

test('formatSimpleTable outputs TSV with null as empty', () => {
  const tsv = formatSimpleTable({
    headers: ['a', 'b'],
    rows: [{ a: '1', b: null }],
  });
  assert.equal(tsv, 'a\tb\n1\t\n');
});

test('selectAnalyticsDataset returns sole analytics_ dataset', () => {
  const id = selectAnalyticsDataset([
    { datasetReference: { datasetId: 'analytics_111' } },
  ]);
  assert.equal(id, 'analytics_111');
});

test('selectAnalyticsDataset prefers explicit dataset when present', () => {
  const id = selectAnalyticsDataset(
    [
      { datasetReference: { datasetId: 'analytics_111' } },
      { datasetReference: { datasetId: 'analytics_222' } },
    ],
    'analytics_222',
  );
  assert.equal(id, 'analytics_222');
});

test('selectAnalyticsDataset throws when preferred missing', () => {
  assert.throws(
    () =>
      selectAnalyticsDataset(
        [{ datasetReference: { datasetId: 'analytics_111' } }],
        'analytics_999',
      ),
    /analytics_999/,
  );
});

test('selectAnalyticsDataset throws when no analytics datasets', () => {
  assert.throws(
    () => selectAnalyticsDataset([{ datasetReference: { datasetId: 'other' } }]),
    (err) => err.message.includes('BigQuery') && err.message.includes('リンク'),
  );
});

test('selectAnalyticsDataset throws when multiple analytics datasets', () => {
  assert.throws(
    () =>
      selectAnalyticsDataset([
        { datasetReference: { datasetId: 'analytics_1' } },
        { datasetReference: { datasetId: 'analytics_2' } },
      ]),
    (err) => err.message.includes('analytics_1') && err.message.includes('analytics_2'),
  );
});

test('buildQueryRequestBody sets standard SQL and timeout', () => {
  assert.deepEqual(buildQueryRequestBody('SELECT 1'), {
    query: 'SELECT 1',
    useLegacySql: false,
    timeoutMs: 120000,
  });
});

test('isMissingTableError matches BigQuery not-found patterns', () => {
  assert.equal(isMissingTableError('Not found: Table project.dataset.table'), true);
  assert.equal(isMissingTableError('Something was not found in location US'), true);
  assert.equal(isMissingTableError('Not found: Dataset project:dataset'), true);
  assert.equal(isMissingTableError('access denied'), false);
  assert.equal(isMissingTableError(''), false);
  assert.equal(isMissingTableError(undefined), false);
});

test('formatBigQueryCliError prefixes SA guidance on 403', () => {
  const out = formatBigQueryCliError({ status: 403, bodyText: 'Permission denied' });
  assert.equal(out, `${SA_KEY_GUIDANCE}\nPermission denied`);
});

test('formatBigQueryCliError appends link guidance for link or analytics hints', () => {
  const body = 'No analytics_* dataset in BigQuery.';
  const out = formatBigQueryCliError({ bodyText: body });
  assert.equal(out, `${body}\n${BQ_LINK_GUIDANCE}`);
});

test('formatBigQueryCliError appends link guidance for missing table body', () => {
  const body = 'Not found: Table x.y.z';
  const out = formatBigQueryCliError({ message: body });
  assert.equal(out, `${body}\n${BQ_LINK_GUIDANCE}`);
});

test('formatBigQueryCliError returns body only for generic errors', () => {
  assert.equal(formatBigQueryCliError({ bodyText: 'query timeout' }), 'query timeout');
  assert.equal(formatBigQueryCliError(new Error('boom')), 'boom');
});

test('parseOptionalInt returns undefined when value omitted', () => {
  assert.equal(parseOptionalInt(undefined, 'days'), undefined);
});

test('parseOptionalInt parses integer strings', () => {
  assert.equal(parseOptionalInt('28', 'days'), 28);
  assert.equal(parseOptionalInt('1', 'limit'), 1);
});

test('parseOptionalInt throws when not an integer', () => {
  assert.throws(() => parseOptionalInt('3.5', 'days'), /days must be an integer/);
  assert.throws(() => parseOptionalInt('abc', 'limit'), /limit must be an integer/);
});

test('createApiError sets status bodyText and message from bodyText', () => {
  const err = createApiError(404, 'not found');
  assert.equal(err.name, 'Error');
  assert.equal(err.message, 'not found');
  assert.equal(err.status, 404);
  assert.equal(err.bodyText, 'not found');
});

test('joinBigQueryJobErrorMessages joins message fields with semicolon', () => {
  assert.equal(
    joinBigQueryJobErrorMessages([{ message: 'first' }, { message: 'second' }]),
    'first; second',
  );
  assert.equal(joinBigQueryJobErrorMessages([]), '');
});

test('createBigQueryJobError sets message and bodyText from joined job errors', () => {
  const err = createBigQueryJobError([{ message: 'first' }, { message: 'second' }]);
  assert.equal(err.name, 'Error');
  assert.equal(err.message, 'first; second');
  assert.equal(err.bodyText, 'first; second');
  assert.equal(err.status, undefined);
});

test('createBigQueryJobError uses empty message when errors empty', () => {
  const err = createBigQueryJobError([]);
  assert.equal(err.message, '');
  assert.equal(err.bodyText, '');
});

test('isGcloudUnsupportedPrintAccessTokenScopesFlag matches missing --scopes CLI support', () => {
  assert.equal(
    isGcloudUnsupportedPrintAccessTokenScopesFlag({
      stderr:
        'ERROR: (gcloud.auth.application-default.print-access-token) unrecognized arguments: --scopes=https://www.googleapis.com/auth/cloud-platform',
    }),
    true,
  );
  assert.equal(
    isGcloudUnsupportedPrintAccessTokenScopesFlag(
      new Error('unrecognized arguments: --scopes=foo'),
    ),
    true,
  );
});

test('isGcloudUnsupportedPrintAccessTokenScopesFlag rejects scope or auth failures', () => {
  assert.equal(
    isGcloudUnsupportedPrintAccessTokenScopesFlag({
      stderr:
        'ERROR: (gcloud.auth.application-default.print-access-token) Invalid value for [--scopes]: Invalid scopes value.',
    }),
    false,
  );
  assert.equal(
    isGcloudUnsupportedPrintAccessTokenScopesFlag({
      stderr: 'ERROR: (gcloud.auth.application-default.print-access-token) There are no credentials',
    }),
    false,
  );
  assert.equal(isGcloudUnsupportedPrintAccessTokenScopesFlag(undefined), false);
});

test('buildBigQueryPollUrl appends jobId location and maxResults', () => {
  const base = 'https://bigquery.googleapis.com/bigquery/v2/projects/p/queries';
  assert.equal(
    buildBigQueryPollUrl(base, { jobId: 'job-1', location: 'US' }, 10000),
    `${base}/job-1?location=US&maxResults=10000`,
  );
  assert.equal(
    buildBigQueryPollUrl(base, { jobId: 'job-2' }, 500),
    `${base}/job-2?location=US&maxResults=500`,
  );
});

test('buildListDatasetsUrl without pageToken has no query string', () => {
  assert.equal(
    buildListDatasetsUrl('my-project'),
    'https://bigquery.googleapis.com/bigquery/v2/projects/my-project/datasets',
  );
});

test('buildListDatasetsUrl with pageToken appends pageToken query param', () => {
  assert.equal(
    buildListDatasetsUrl('my-project', 'token-abc'),
    'https://bigquery.googleapis.com/bigquery/v2/projects/my-project/datasets?pageToken=token-abc',
  );
});

test('buildBigQueryQueriesBaseUrl includes project in path', () => {
  assert.equal(
    buildBigQueryQueriesBaseUrl('agrr-475323'),
    'https://bigquery.googleapis.com/bigquery/v2/projects/agrr-475323/queries',
  );
});

test('resolveGa4BqProject prefers cli over env and default', () => {
  assert.equal(resolveGa4BqProject('cli-p', 'env-p', 'default-p'), 'cli-p');
  assert.equal(resolveGa4BqProject(undefined, 'env-p', 'default-p'), 'env-p');
  assert.equal(resolveGa4BqProject(undefined, undefined, 'default-p'), 'default-p');
});

test('resolveGa4BqDataset prefers cli over env', () => {
  assert.equal(resolveGa4BqDataset('cli-d', 'env-d'), 'cli-d');
  assert.equal(resolveGa4BqDataset(undefined, 'env-d'), 'env-d');
  assert.equal(resolveGa4BqDataset(undefined, undefined), undefined);
});

test('shouldBreakPollWithoutJobId matches poll loop break without jobId', () => {
  assert.equal(shouldBreakPollWithoutJobId(true, undefined), false);
  assert.equal(shouldBreakPollWithoutJobId(false, { jobId: 'x' }), false);
  assert.equal(shouldBreakPollWithoutJobId(false, { jobId: undefined }), true);
  assert.equal(shouldBreakPollWithoutJobId(false, undefined), true);
});