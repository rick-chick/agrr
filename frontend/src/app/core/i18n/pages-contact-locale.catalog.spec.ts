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

/** Keys rendered on the public /contact page (see ContactComponent). */
const PAGES_CONTACT_KEYS = [
  'pages.contact.heading',
  'pages.contact.intro',
  'pages.contact.email_section_title',
  'pages.contact.email_intro',
  'pages.contact.email_note',
  'pages.contact.notes_title',
  'pages.contact.faq_title',
  'pages.contact.faq_intro',
  'pages.contact.footer_message'
] as const;

const UNPUBLISHED_SUPPORT_EMAIL = 'support@agrr.net';

const locales: { name: string; catalog: JsonRecord }[] = [
  { name: 'ja', catalog: ja as JsonRecord },
  { name: 'en', catalog: en as JsonRecord },
  { name: 'in', catalog: inLocale as JsonRecord }
];

describe('pages.contact i18n catalog', () => {
  for (const { name, catalog } of locales) {
    describe(name, () => {
      for (const key of PAGES_CONTACT_KEYS) {
        it(`defines ${key}`, () => {
          const value = getNested(catalog, key);
          expect(typeof value).toBe('string');
          expect((value as string).trim().length).toBeGreaterThan(0);
        });
      }

      it('does not publish the unsupported support@agrr.net address on the contact page copy', () => {
        const contact = getNested(catalog, 'pages.contact') as JsonRecord;
        const serialized = JSON.stringify(contact);
        expect(serialized).not.toContain(UNPUBLISHED_SUPPORT_EMAIL);
        expect(serialized).not.toContain('mailto:');

        const sectionTitle = getNested(catalog, 'pages.contact.email_section_title') as string;
        const intro = getNested(catalog, 'pages.contact.email_intro') as string;
        expect(sectionTitle.toLowerCase()).not.toMatch(/メールでの|email contact/i);
        expect(intro.toLowerCase()).not.toMatch(/メールアドレスまで|following email address/i);
      });

      it('keeps about operator contact_html on the contact-form link only', () => {
        const contactHtml = getNested(catalog, 'pages.about.operator.contact_html') as string;
        expect(contactHtml).toBeTruthy();
        expect(contactHtml).not.toContain('email_link');
        expect(contactHtml).not.toContain(UNPUBLISHED_SUPPORT_EMAIL);
        expect(contactHtml).toContain('{{contact_link}}');
      });
    });
  }
});