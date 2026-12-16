import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  ANALYTICS_BLOCKED_URL_PATTERNS,
  collectSettingsForPreset,
} from './lighthouse-ci-lhci-settings-lib.mjs';

test('collectSettingsForPreset maps semantic mobile to formFactor (not invalid preset)', () => {
  const settings = collectSettingsForPreset('mobile');
  assert.equal(settings.formFactor, 'mobile');
  assert.equal(settings.preset, undefined);
  assert.equal(settings.screenEmulation?.mobile, true);
  assert.deepEqual(settings.blockedUrlPatterns, ANALYTICS_BLOCKED_URL_PATTERNS);
  assert.ok(
    settings.blockedUrlPatterns.some((p) => p.includes('google-analytics')),
    'mobile settings must block google-analytics',
  );
  assert.ok(
    settings.blockedUrlPatterns.some((p) => p.includes('googletagmanager')),
    'mobile settings must block googletagmanager',
  );
});

test('collectSettingsForPreset passes through desktop preset with analytics blocked', () => {
  assert.deepEqual(collectSettingsForPreset('desktop'), {
    preset: 'desktop',
    blockedUrlPatterns: ANALYTICS_BLOCKED_URL_PATTERNS,
  });
  const patterns = collectSettingsForPreset('desktop').blockedUrlPatterns;
  assert.ok(patterns.some((p) => p.includes('google-analytics')));
  assert.ok(patterns.some((p) => p.includes('googletagmanager')));
});
