import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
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

function extractGaScriptFromHtml(htmlPath) {
  const html = readFileSync(htmlPath, 'utf8');
  const gaBlock =
    html.match(/<!-- agrr-research-ga:start -->[\s\S]*?<!-- agrr-research-ga:end -->/)?.[0] ?? '';
  assert.ok(gaBlock.length > 0, `${htmlPath} must contain agrr-research-ga block`);
  const scriptBody = gaBlock.match(/<script>([\s\S]*?)<\/script>/)?.[1];
  assert.ok(scriptBody, 'GA block must contain inline script body');
  return scriptBody;
}

function pageViewEntries(dataLayer) {
  return dataLayer.filter((entry) => {
    const args = Array.from(entry);
    return args[0] === 'event' && args[1] === 'page_view';
  });
}

/** Run shipped GA IIFE with a minimal browser-like fake (manual setTimeout flush). */
function runGaSnippetInFakeBrowser(scriptSource, locationInit) {
  const timeoutQueue = [];
  const dclListeners = [];
  const popstateListeners = [];

  const location = {
    hostname: locationInit.hostname,
    pathname: locationInit.pathname,
    search: locationInit.search ?? '',
    hash: locationInit.hash ?? '',
  };

  const dataLayer = [];
  const head = { appendChild() {} };
  const document = {
    head,
    createElement(tag) {
      return { tagName: String(tag).toUpperCase(), async: false, src: '' };
    },
    addEventListener(type, fn) {
      if (type === 'DOMContentLoaded') dclListeners.push(fn);
    },
  };

  const baseOrigin = () => `https://${location.hostname}`;

  function applyUrlToLocation(urlObj) {
    location.pathname = urlObj.pathname;
    location.search = urlObj.search;
    location.hash = urlObj.hash;
  }

  function resolveHistoryUrl(url) {
    const base = `${baseOrigin()}${location.pathname}${location.search}${location.hash}`;
    if (url === '' || url === null || url === undefined) {
      return new URL(base);
    }
    return new URL(url, base);
  }

  const history = {
    pushState(_state, _title, url) {
      applyUrlToLocation(resolveHistoryUrl(url));
    },
    replaceState(_state, _title, url) {
      applyUrlToLocation(resolveHistoryUrl(url));
    },
  };

  const window = {
    location,
    dataLayer,
    history,
    addEventListener(type, fn) {
      if (type === 'popstate') popstateListeners.push(fn);
    },
  };

  const sandbox = {
    window,
    document,
    history,
    dataLayer,
    setTimeout(fn, _ms) {
      timeoutQueue.push(fn);
      return timeoutQueue.length;
    },
    Date,
  };

  vm.createContext(sandbox);
  vm.runInContext(scriptSource, sandbox);

  function flushTimeouts() {
    const pending = timeoutQueue.splice(0);
    for (const fn of pending) fn();
  }

  return {
    dataLayer,
    fireDOMContentLoaded() {
      for (const fn of dclListeners) fn();
    },
    flushTimeouts,
    pushState(state, title, url) {
      history.pushState(state, title, url);
      flushTimeouts();
    },
    replaceState(state, title, url) {
      history.replaceState(state, title, url);
      flushTimeouts();
    },
    firePopstate() {
      for (const fn of popstateListeners) fn();
      flushTimeouts();
    },
    setLocation(partial) {
      Object.assign(location, partial);
    },
    pageViewCount() {
      return pageViewEntries(dataLayer).length;
    },
    pageViewPaths() {
      return pageViewEntries(dataLayer).map((entry) => Array.from(entry)[2]?.page_path);
    },
  };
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

  it('requires manual page_view with same-path dedupe (#1464)', () => {
    const missingDedupe = `<!-- agrr-research-ga:start -->
<script>
(function () {
  if (location.hostname !== 'agrr.net') return;
  gtag('config', 'G-X', { anonymize_ip: true });
  gtag('event', 'page_view', { page_path: location.pathname });
})();
</script>
<!-- agrr-research-ga:end -->`;
    const errors = verifyResearchGaSnippetInContent(missingDedupe);
    assert.ok(errors.some((e) => e.includes('send_page_view: false')));
    assert.ok(errors.some((e) => e.includes('lastSentPagePath')));
    assert.ok(errors.some((e) => e.includes('agrrResearchTrackPageView')));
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

  it('dedupes page_view on pathname+search via lastSentPagePath (#1464)', () => {
    const src = readRubySource();
    assert.match(src, /send_page_view:\s*false/);
    assert.match(src, /lastSentPagePath/);
    assert.match(src, /agrrResearchTrackPageView/);
    assert.match(src, /pagePath\s*===\s*lastSentPagePath/);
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

describe('public/research/404.html GA snippet runtime (path-only dedup)', () => {
  const scriptSource = () => extractGaScriptFromHtml(SAMPLE_HTML);

  it('does not emit page_view on localhost (hostname guard, not dedup)', () => {
    const harness = runGaSnippetInFakeBrowser(scriptSource(), {
      hostname: 'localhost',
      pathname: '/research/research_reports/a.html',
    });
    harness.fireDOMContentLoaded();
    harness.replaceState({}, '', '/research/research_reports/a.html');
    harness.pushState({}, '', '/research/research_reports/a.html');
    assert.equal(harness.pageViewCount(), 0, 'localhost must not send page_view');
  });

  it('dedupes same path+search on DCL, replaceState, and pushState; fires on navigation, hash skip, return, query change', () => {
    const harness = runGaSnippetInFakeBrowser(scriptSource(), {
      hostname: 'agrr.net',
      pathname: '/research/research_reports/a.html',
    });

    harness.fireDOMContentLoaded();
    assert.equal(harness.pageViewCount(), 1, 'DCL initial page_view');
    assert.equal(harness.pageViewPaths()[0], '/research/research_reports/a.html');

    harness.replaceState({}, '', '/research/research_reports/a.html');
    harness.pushState({}, '', '/research/research_reports/a.html');
    assert.equal(
      harness.pageViewCount(),
      1,
      'same path via replaceState and pushState must not duplicate',
    );

    harness.pushState({}, '', '/research/research_reports/b.html');
    assert.equal(harness.pageViewCount(), 2, 'new path must fire second page_view');
    assert.equal(harness.pageViewPaths()[1], '/research/research_reports/b.html');

    harness.pushState({}, '', '/research/research_reports/b.html#section');
    assert.equal(harness.pageViewCount(), 2, 'hash-only change must not fire');

    harness.setLocation({
      pathname: '/research/research_reports/a.html',
      search: '',
      hash: '',
    });
    harness.firePopstate();
    assert.equal(harness.pageViewCount(), 3, 'return to a.html via popstate must fire');
    assert.equal(harness.pageViewPaths()[2], '/research/research_reports/a.html');

    harness.pushState({}, '', '/research/research_reports/a.html?v=1');
    assert.equal(harness.pageViewCount(), 4, 'query change must fire fourth page_view');
    assert.equal(harness.pageViewPaths()[3], '/research/research_reports/a.html?v=1');
  });
});