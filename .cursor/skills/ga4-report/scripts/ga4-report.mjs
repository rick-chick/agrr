#!/usr/bin/env node
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { parseArgs } from 'node:util';

import {
  ADC_RELOGIN_GUIDANCE,
  buildBigQueryPollUrl,
  buildBigQueryQueriesBaseUrl,
  buildBigQuerySql,
  buildListDatasetsUrl,
  buildQueryRequestBody,
  createApiError,
  createBigQueryJobError,
  formatBigQueryCliError,
  formatSimpleTable,
  isGcloudUnsupportedPrintAccessTokenScopesFlag,
  parseBigQueryResponse,
  parseOptionalInt,
  resolveGa4BqDataset,
  resolveGa4BqProject,
  selectAnalyticsDataset,
  shouldBreakPollWithoutJobId,
} from './ga4-report-lib.mjs';

const execFileAsync = promisify(execFile);

const DEFAULT_PROJECT = 'agrr-475323';
const DEFAULT_DAYS = 28;
const CLOUD_PLATFORM_SCOPE = 'https://www.googleapis.com/auth/cloud-platform';

const HELP = `Usage: node ga4-report.mjs [options]

Options:
  --report <name>    summary | pages | events | ux (default: summary)
  --days <n>         1–365 (default: ${DEFAULT_DAYS})
  --limit <n>        1–1000 (report default if omitted)
  --source <name>    daily | intraday (default: daily)
  --project <id>     GCP project (default: ${DEFAULT_PROJECT}, env GA4_BQ_PROJECT)
  --dataset <id>     BigQuery dataset (env GA4_BQ_DATASET, else auto-discover)
  --json             Output parsed JSON instead of TSV
  --help             Show this help
`;

function printHelp() {
  process.stdout.write(HELP);
}

function sleep(ms) {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

async function printAccessTokenViaGcloud(extraArgs = []) {
  const { stdout } = await execFileAsync('gcloud', [
    'auth',
    'application-default',
    'print-access-token',
    ...extraArgs,
  ]);
  const token = stdout.trim();
  if (!token) {
    throw new Error('empty token');
  }
  return token;
}

function fatalAdcTokenError() {
  process.stderr.write('ERROR: No application-default access token with cloud-platform scope.\n');
  process.stderr.write('Run:\n');
  process.stderr.write(`${ADC_RELOGIN_GUIDANCE}\n`);
  process.exit(1);
}

async function getAccessToken() {
  try {
    return await printAccessTokenViaGcloud(['--scopes', CLOUD_PLATFORM_SCOPE]);
  } catch (scopedErr) {
    if (isGcloudUnsupportedPrintAccessTokenScopesFlag(scopedErr)) {
      try {
        return await printAccessTokenViaGcloud();
      } catch {
        fatalAdcTokenError();
      }
    }
    fatalAdcTokenError();
  }
}

async function fetchJson(url, { method = 'GET', token, project, body } = {}) {
  const headers = {
    Authorization: `Bearer ${token}`,
    'x-goog-user-project': project,
  };
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
  }
  const res = await fetch(url, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const bodyText = await res.text();
  return { status: res.status, bodyText };
}

async function listDatasets(project, token) {
  const items = [];
  let pageToken = '';
  for (;;) {
    const url = buildListDatasetsUrl(project, pageToken);
    const { status, bodyText } = await fetchJson(url, { token, project });
    if (status !== 200) {
      throw createApiError(status, bodyText);
    }
    const data = JSON.parse(bodyText);
    if (Array.isArray(data.datasets)) {
      items.push(...data.datasets);
    }
    pageToken = data.nextPageToken ?? '';
    if (!pageToken) {
      break;
    }
  }
  return items;
}

async function runBigQueryQuery(project, token, sql) {
  const base = buildBigQueryQueriesBaseUrl(project);
  const { status, bodyText } = await fetchJson(base, {
    method: 'POST',
    token,
    project,
    body: buildQueryRequestBody(sql),
  });
  let data;
  if (status !== 200) {
    throw createApiError(status, bodyText);
  }
  data = JSON.parse(bodyText);

  const deadline = Date.now() + 60_000;
  while (!data.jobComplete && Date.now() < deadline) {
    await sleep(1000);
    if (shouldBreakPollWithoutJobId(data.jobComplete, data.jobReference)) {
      break;
    }
    const pollUrl = buildBigQueryPollUrl(base, data.jobReference, 10000);
    const poll = await fetchJson(pollUrl, { token, project });
    if (poll.status !== 200) {
      throw createApiError(poll.status, poll.bodyText);
    }
    data = JSON.parse(poll.bodyText);
  }

  if (!data.jobComplete) {
    throw new Error('BigQuery query did not complete within 60 seconds');
  }
  if (data.errors?.length) {
    throw createBigQueryJobError(data.errors);
  }
  return data;
}

async function main() {
  let values;
  try {
    values = parseArgs({
      options: {
        report: { type: 'string', default: 'summary' },
        days: { type: 'string', default: String(DEFAULT_DAYS) },
        limit: { type: 'string' },
        source: { type: 'string', default: 'daily' },
        project: { type: 'string' },
        dataset: { type: 'string' },
        json: { type: 'boolean', default: false },
        help: { type: 'boolean', default: false },
      },
      strict: true,
      allowPositionals: false,
    }).values;
  } catch (err) {
    process.stderr.write(`${err.message}\n`);
    printHelp();
    process.exit(2);
  }

  if (values.help) {
    printHelp();
    process.exit(0);
  }

  const project = resolveGa4BqProject(
    values.project,
    process.env.GA4_BQ_PROJECT,
    DEFAULT_PROJECT,
  );
  const report = values.report;
  const days = parseOptionalInt(values.days, 'days');
  const limit = parseOptionalInt(values.limit, 'limit');
  const source = values.source;

  const token = await getAccessToken();

  try {
    const envDataset = resolveGa4BqDataset(values.dataset, process.env.GA4_BQ_DATASET);
    let datasetId = envDataset;
    const datasets = await listDatasets(project, token);
    datasetId = selectAnalyticsDataset(datasets, datasetId);

    const datasetRef = `${project}.${datasetId}`;
    const sql = buildBigQuerySql({
      report,
      datasetRef,
      days,
      limit,
      source,
    });

    const response = await runBigQueryQuery(project, token, sql);
    const parsed = parseBigQueryResponse(response);

    if (values.json) {
      process.stdout.write(`${JSON.stringify(parsed, null, 2)}\n`);
    } else {
      process.stdout.write(formatSimpleTable(parsed));
    }
  } catch (err) {
    process.stderr.write(`${formatBigQueryCliError(err)}\n`);
    process.exit(1);
  }
}

main();