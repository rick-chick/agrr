import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, it } from 'node:test';

import {
  listResearchHtmlPathsWithGa,
  verifyAllResearchHtmlGaSnippets,
  verifyResearchGaSnippetInContent,
} from './inject-research-google-analytics-lib.mjs';

const REPO_ROOT = join(fileURLToPath(new URL('.', import.meta.url)), '../../../..');
const RESEARCH_DIR = join(REPO_ROOT, 'public/research');
const RUBY_SCRIPT = join(
  REPO_ROOT,
  '.cursor/skills/research-tools/scripts/inject-research-google-analytics.rb',
);
const SAMPLE_HTML = join(REPO_ROOT, 'public/research/404.html');

function readRubySource() {
  return readFileSync(RUBY_SCRIPT, 'utf8');
}

describe('verifyResearchGaSnippetInContent', () => {
  it('rejects missing markers and static gtag.js injection', () => {
    assert.deepEqual(verifyResearchGaSnippetInContent('<html></html>'), [
      'missing agrr-research-ga markers',
    ]);

    const badBlock = `<!-- agrr-research-ga:start -->
<script async src="https://www.googletagmanager.com/gtag/js?id=G-X"></script>
<!-- agrr-research-ga:end -->`;
    assert.ok(
      verifyResearchGaSnippetInContent(badBlock).some((e) =>
        e.includes('static gtag.js'),
      ),
    );
  });
});

describe('inject-research-google-analytics.rb SNIPPET contract', () => {
  it('limits GA to agrr.net / www.agrr.net via location.hostname guard', () => {
    const src = readRubySource();
    assert.match(src, /location\.hostname/, 'must check window.location.hostname');
    assert.match(src, /agrr\.net/, 'must reference agrr.net');
    assert.match(src, /www\.agrr\.net/, 'must reference www.agrr.net');
    assert.match(
      src,
      /hostname\s*!==\s*["']agrr\.net["']|["']agrr\.net["'].*hostname|agrr\.net["'].*www\.agrr\.net/,
      'must compare hostname against production allowlist',
    );
  });

  it('does not inject a static gtag.js script tag (dynamic insert only)', () => {
    const src = readRubySource();
    assert.doesNotMatch(
      src,
      /<script\s+async\s+src=["']https:\/\/www\.googletagmanager\.com\/gtag\/js/,
      'static async gtag.js script tag must not appear in SNIPPET',
    );
    assert.match(
      src,
      /createElement\s*\(\s*["']script["']\s*\)/,
      'must dynamically create script element for gtag.js',
    );
  });

  it('keeps agrr-research-ga markers', () => {
    const src = readRubySource();
    assert.match(src, /agrr-research-ga:start/);
    assert.match(src, /agrr-research-ga:end/);
  });
});

describe('public/research GA snippet inventory', () => {
  it('lists 124 static HTML pages with agrr-research-ga markers', () => {
    const paths = listResearchHtmlPathsWithGa(RESEARCH_DIR);
    assert.equal(paths.length, 124);
    assert.ok(paths.includes('404.html'));
    assert.ok(
      paths.includes(
        'research_reports/tomato/02_nutrition/npk_absorption.html',
      ),
    );
    assert.ok(
      paths.includes(
        'en/research_reports/tomato/03_pest_disease/major_pests.html',
      ),
    );
  });

  it('every generated page passes hostname guard and dynamic gtag contract', () => {
    const { paths, failures } = verifyAllResearchHtmlGaSnippets(RESEARCH_DIR);
    assert.equal(paths.length, 124);
    assert.deepEqual(
      failures,
      [],
      failures.map((f) => `${f.path}: ${f.errors.join(', ')}`).join('\n'),
    );
  });
});

describe('public/research/404.html GA snippet', () => {
  it('has hostname guard and no static gtag.js script tag', () => {
    const html = readFileSync(SAMPLE_HTML, 'utf8');
    assert.deepEqual(verifyResearchGaSnippetInContent(html), []);
  });
});