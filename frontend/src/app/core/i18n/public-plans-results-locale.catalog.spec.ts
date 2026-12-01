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

const PUBLIC_PLANS_RESULTS_UI_KEYS = [
  'public_plans.results.gantt_save.cta',
  'public_plans.results.gantt_save.hint',
  'public_plans.results.private_value_preview.toggle_summary',
  'public_plans.results.private_value_preview.toggle_summary_logged_in',
  'public_plans.results.private_value_preview.lead',
  'public_plans.results.private_value_preview.weather_reschedule.title',
  'public_plans.results.private_value_preview.weather_reschedule.description',
  'public_plans.results.private_value_preview.learn_loop.title',
  'public_plans.results.private_value_preview.learn_loop.description',
  'public_plans.results.private_value_preview.work_gdd_comparison.title',
  'public_plans.results.private_value_preview.work_gdd_comparison.description',
  'public_plans.results.next_steps.title',
  'public_plans.results.next_steps.lead',
  'public_plans.results.next_steps.step_label.1',
  'public_plans.results.next_steps.step_label.2',
  'public_plans.results.next_steps.step_label.3',
  'public_plans.results.next_steps.save.title',
  'public_plans.results.next_steps.save.description',
  'public_plans.results.next_steps.task_schedule.title',
  'public_plans.results.next_steps.task_schedule.description',
  'public_plans.results.next_steps.work_record.title',
  'public_plans.results.next_steps.work_record.description',
  'public_plans.results.next_steps.cta.login_save',
  'public_plans.results.next_steps.cta.save',
  'public_plans.results.next_steps.cta.task_schedule',
  'public_plans.results.next_steps.cta.work_record',
  'public_plans.results.next_steps.completed',
  'public_plans.results.next_steps.locked_hint'
] as const;

const locales: { name: string; catalog: JsonRecord }[] = [
  { name: 'ja', catalog: ja as JsonRecord },
  { name: 'en', catalog: en as JsonRecord },
  { name: 'in', catalog: inLocale as JsonRecord }
];

describe('public_plans.results i18n catalog', () => {
  for (const { name, catalog } of locales) {
    describe(name, () => {
      for (const key of PUBLIC_PLANS_RESULTS_UI_KEYS) {
        it(`defines ${key} as human-readable text`, () => {
          const value = getNested(catalog, key);
          expect(typeof value).toBe('string');
          const text = value as string;
          expect(text.trim().length).toBeGreaterThan(0);
          expect(text).not.toBe(key);
        });
      }
    });
  }
});