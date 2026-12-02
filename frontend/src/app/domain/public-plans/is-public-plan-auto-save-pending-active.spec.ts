import { describe, expect, it } from 'vitest';
import { isPublicPlanAutoSavePendingActive } from './is-public-plan-auto-save-pending-active';

describe('isPublicPlanAutoSavePendingActive', () => {
  it('is active when logged in with matching pending plan id', () => {
    expect(
      isPublicPlanAutoSavePendingActive(true, 1, { planId: 1, at: '2026-01-01' })
    ).toBe(true);
  });

  it('is inactive for guests or mismatched plan ids', () => {
    expect(isPublicPlanAutoSavePendingActive(false, 1, { planId: 1, at: 'x' })).toBe(false);
    expect(isPublicPlanAutoSavePendingActive(true, 2, { planId: 1, at: 'x' })).toBe(false);
    expect(isPublicPlanAutoSavePendingActive(true, 1, null)).toBe(false);
  });
});