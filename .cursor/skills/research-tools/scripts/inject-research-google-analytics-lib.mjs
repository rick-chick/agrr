import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

export const RESEARCH_GA_MARKER_START = '<!-- agrr-research-ga:start -->';
export const RESEARCH_GA_MARKER_END = '<!-- agrr-research-ga:end -->';

const STATIC_GTAG_SCRIPT_RE =
  /<script\s+async\s+src=["']https:\/\/www\.googletagmanager\.com\/gtag\/js/;

/**
 * @param {string} content
 * @returns {string}
 */
export function extractResearchGaBlock(content) {
  const match = content.match(
    /<!-- agrr-research-ga:start -->[\s\S]*?<!-- agrr-research-ga:end -->/,
  );
  return match?.[0] ?? '';
}

/**
 * @param {string} content
 * @returns {string[]}
 */
export function verifyResearchGaSnippetInContent(content) {
  const errors = [];
  const block = extractResearchGaBlock(content);
  if (!block) {
    errors.push('missing agrr-research-ga markers');
    return errors;
  }
  if (!block.includes('location.hostname')) {
    errors.push('GA block must guard on location.hostname');
  }
  if (!block.includes('agrr.net')) {
    errors.push('GA block must reference agrr.net');
  }
  if (!block.includes('www.agrr.net')) {
    errors.push('GA block must reference www.agrr.net');
  }
  if (STATIC_GTAG_SCRIPT_RE.test(block)) {
    errors.push('GA block must not use static gtag.js script tag');
  }
  if (!/createElement\s*\(\s*['"]script['"]\s*\)/.test(block)) {
    errors.push('GA block must dynamically create script element for gtag.js');
  }
  if (!block.includes('send_page_view: false')) {
    errors.push('gtag config must set send_page_view: false (manual page_view events only)');
  }
  if (!block.includes('lastSentPagePath')) {
    errors.push('GA block must track lastSentPagePath for same-path page_view dedupe');
  }
  if (!block.includes('agrrResearchTrackPageView')) {
    errors.push('GA block must define agrrResearchTrackPageView for path-only tracking');
  }
  if (!/pagePath\s*===\s*lastSentPagePath/.test(block)) {
    errors.push(
      'agrrResearchTrackPageView must skip consecutive duplicate pathname+search (pagePath === lastSentPagePath)',
    );
  }
  return errors;
}

/**
 * @param {string} dir
 * @returns {string[]}
 */
function walkHtmlFiles(dir) {
  /** @type {string[]} */
  const out = [];
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) {
      out.push(...walkHtmlFiles(full));
    } else if (name.endsWith('.html')) {
      out.push(full);
    }
  }
  return out;
}

/**
 * @param {string} researchDir absolute path to public/research
 * @returns {string[]} relative posix paths
 */
export function listResearchHtmlPathsWithGa(researchDir) {
  return walkHtmlFiles(researchDir)
    .filter((full) => readFileSync(full, 'utf8').includes(RESEARCH_GA_MARKER_START))
    .map((full) => full.slice(researchDir.length + 1).split('\\').join('/'))
    .sort();
}

/**
 * @param {string} researchDir
 * @returns {{ paths: string[]; failures: { path: string; errors: string[] }[] }}
 */
export function verifyAllResearchHtmlGaSnippets(researchDir) {
  const paths = listResearchHtmlPathsWithGa(researchDir);
  /** @type {{ path: string; errors: string[] }[]} */
  const failures = [];
  for (const rel of paths) {
    const content = readFileSync(join(researchDir, rel), 'utf8');
    const errors = verifyResearchGaSnippetInContent(content);
    if (errors.length > 0) {
      failures.push({ path: rel, errors });
    }
  }
  return { paths, failures };
}