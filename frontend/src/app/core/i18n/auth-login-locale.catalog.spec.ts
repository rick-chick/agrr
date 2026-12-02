import { describe, expect, it } from 'vitest';

import en from '../../../assets/i18n/en.json';
import inLocale from '../../../assets/i18n/in.json';
import ja from '../../../assets/i18n/ja.json';

type JsonRecord = Record<string, unknown>;

function getNested(obj: JsonRecord, path: string): unknown {
  return path.split('.').reduce<unknown>((current, key) => {
    if (current == null || typeof current !== 'object') return undefined;
    return (current as JsonRecord)[key];
  }, obj);
}

/** Keys referenced by login.component template. */
const AUTH_LOGIN_KEYS = [
  'auth.login.title',
  'auth.login.subtitle',
  'auth.login.auto_save_banner',
  'auth.login.reassurance.free',
  'auth.login.reassurance.quick_signin',
  'auth.login.reassurance.google_scopes',
  'auth.login.in_app_browser.title',
  'auth.login.in_app_browser.body',
  'auth.login.in_app_browser.copy_url',
  'auth.login.in_app_browser.copy_success',
  'auth.login.benefits.title',
  'auth.login.benefits.save',
  'auth.login.benefits.work',
  'auth.login.benefits.reschedule',
  'auth.login.google_button',
  'auth.login.dev_login_title',
  'auth.login.dev_login_as_developer',
  'auth.login.dev_login_as_farmer',
  'auth.login.dev_login_as_researcher',
  'auth.login.dev_login_note',
  'auth.login.errors.oauth_denied',
  'auth.login.errors.csrf_mismatch',
  'auth.login.errors.token_exchange_failed',
  'auth.login.errors.authentication_failed',
  'auth.login.errors.oauth_not_configured',
  'auth.login.errors.unknown'
] as const;

/** in locale must not reuse English copy for these keys (visual-review #7). */
const IN_LOCALE_MUST_DIFFER_FROM_EN = [
  'auth.login.subtitle',
  'auth.login.auto_save_banner',
  'auth.login.dev_login_note'
] as const;

const locales: { name: string; catalog: JsonRecord }[] = [
  { name: 'ja', catalog: ja as JsonRecord },
  { name: 'en', catalog: en as JsonRecord },
  { name: 'in', catalog: inLocale as JsonRecord }
];

describe('auth.login i18n catalog', () => {
  for (const { name, catalog } of locales) {
    describe(name, () => {
      for (const key of AUTH_LOGIN_KEYS) {
        it(`defines ${key}`, () => {
          const value = getNested(catalog, key);
          expect(typeof value).toBe('string');
          expect((value as string).trim().length).toBeGreaterThan(0);
        });
      }
    });
  }

  it('uses Hindi (not English copy) for in locale subtitle and dev note', () => {
    for (const key of IN_LOCALE_MUST_DIFFER_FROM_EN) {
      const inValue = getNested(inLocale as JsonRecord, key) as string;
      const enValue = getNested(en as JsonRecord, key) as string;
      expect(inValue, `${key} must not match en.json`).not.toBe(enValue);
    }
  });

  const DISALLOWED_NAME_PROFILE = {
    ja: /氏名|プロフィール/,
    en: /\bname\b|\bprofile\b/i,
    in: /नाम|प्रोफ़ाइल|प्रोफाइल/,
  } as const;

  for (const { name, catalog } of locales) {
    it(`${name}: google_scopes describes email-only (no name/profile)`, () => {
      const value = getNested(catalog, 'auth.login.reassurance.google_scopes') as string;
      expect(value).toMatch(/メール|email|ईमेल/i);
      expect(value, `must not mention name/profile in ${name}`).not.toMatch(
        DISALLOWED_NAME_PROFILE[name as keyof typeof DISALLOWED_NAME_PROFILE],
      );
    });
  }
});
