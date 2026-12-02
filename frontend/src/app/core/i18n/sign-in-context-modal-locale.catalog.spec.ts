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

const SIGN_IN_CONTEXT_MODAL_KEYS = [
  'shared.sign_in_context_modal.default_title',
  'shared.sign_in_context_modal.cancel',
  'public_plans.results.task_schedule_preview.title',
  'public_plans.results.task_schedule_preview.lead',
  'public_plans.results.task_schedule_preview.remaining',
  'public_plans.results.task_schedule_preview.cta',
  'public_plans.results.task_schedule_preview.locked_placeholder',
  'public_plans.results.unsaved_edits_banner.message',
  'public_plans.results.unsaved_edits_banner.cta',
  'public_plans.results.sign_in_modal.save_plan_title',
  'public_plans.results.sign_in_modal.save_plan_description',
  'public_plans.optimizing.auto_save.lead',
  'public_plans.optimizing.auto_save.cta',
  'public_plans.optimizing.auto_save.status_active',
  'public_plans.optimizing.auto_save.modal_title',
  'public_plans.optimizing.auto_save.modal_description',
  'entrySchedule.signinCallout.modal_title',
  'entrySchedule.signinCallout.modal_description'
] as const;

const locales: { name: string; catalog: JsonRecord }[] = [
  { name: 'ja', catalog: ja as JsonRecord },
  { name: 'en', catalog: en as JsonRecord },
  { name: 'in', catalog: inLocale as JsonRecord }
];

describe('shared.sign_in_context_modal i18n catalog', () => {
  for (const { name, catalog } of locales) {
    describe(name, () => {
      for (const key of SIGN_IN_CONTEXT_MODAL_KEYS) {
        it(`defines ${key}`, () => {
          const value = getNested(catalog, key);
          expect(typeof value).toBe('string');
          expect((value as string).trim().length).toBeGreaterThan(0);
        });
      }
    });
  }
});