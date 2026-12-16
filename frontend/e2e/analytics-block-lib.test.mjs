import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import { ANALYTICS_HOST_RESOLVER_RULES } from './analytics-block-lib.mjs';

const HOST_PATTERNS = [
  '*.googletagmanager.com',
  'googletagmanager.com',
  '*.google-analytics.com',
  'google-analytics.com',
  'analytics.google.com',
  'stats.g.doubleclick.net',
  '*.googleadservices.com',
  'googleadservices.com',
];

const PLAYWRIGHT_CONFIGS = [
  'playwright.config.ts',
  'playwright.production-smoke.config.ts',
  'playwright.research.config.ts',
];

test('ANALYTICS_HOST_RESOLVER_RULES maps analytics hosts to ~NOTFOUND', () => {
  assert.match(ANALYTICS_HOST_RESOLVER_RULES, /~NOTFOUND/);
  for (const host of HOST_PATTERNS) {
    assert.ok(
      ANALYTICS_HOST_RESOLVER_RULES.includes(`MAP ${host} ~NOTFOUND`),
      `expected MAP rule for ${host}`,
    );
  }
});

test('playwright configs import ANALYTICS_HOST_RESOLVER_RULES and set launchOptions', () => {
  const frontendRoot = join(import.meta.dirname, '..');
  for (const name of PLAYWRIGHT_CONFIGS) {
    const text = readFileSync(join(frontendRoot, name), 'utf8');
    assert.match(text, /ANALYTICS_HOST_RESOLVER_RULES/);
    assert.match(text, /from\s+['"]\.\/e2e\/analytics-block-lib\.mjs['"]/);
    assert.match(text, /launchOptions/);
    assert.match(text, /--host-resolver-rules=/);
  }
});