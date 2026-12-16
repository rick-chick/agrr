import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, it } from 'node:test';

const REPO_ROOT = join(fileURLToPath(new URL('.', import.meta.url)), '../../../..');
const RUBY_SCRIPT = join(
  REPO_ROOT,
  '.cursor/skills/research-tools/scripts/inject-research-google-analytics.rb',
);
const SAMPLE_HTML = join(REPO_ROOT, 'public/research/404.html');

function readRubySource() {
  return readFileSync(RUBY_SCRIPT, 'utf8');
}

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

describe('public/research/404.html GA snippet', () => {
  it('has hostname guard and no static gtag.js script tag', () => {
    const html = readFileSync(SAMPLE_HTML, 'utf8');
    const gaBlock =
      html.match(/<!-- agrr-research-ga:start -->[\s\S]*?<!-- agrr-research-ga:end -->/)?.[0] ??
      '';
    assert.ok(gaBlock.length > 0, '404.html must contain agrr-research-ga block');
    assert.match(gaBlock, /location\.hostname/, 'generated HTML must guard on hostname');
    assert.match(gaBlock, /agrr\.net/);
    assert.match(gaBlock, /www\.agrr\.net/);
    assert.doesNotMatch(
      gaBlock,
      /<script\s+async\s+src=["']https:\/\/www\.googletagmanager\.com\/gtag\/js/,
      'generated HTML must not use static gtag.js tag',
    );
  });
});