import { describe, expect, it } from 'vitest';
import { resolvePublicPlanHandoffPlanId } from './resolve-public-plan-handoff-plan-id';

describe('resolvePublicPlanHandoffPlanId', () => {
  it('prefers pending save plan id over store plan id', () => {
    expect(
      resolvePublicPlanHandoffPlanId({ planId: 12, at: '2026-01-01' }, 88)
    ).toBe(12);
  });

  it('falls back to store plan id when pending is absent', () => {
    expect(resolvePublicPlanHandoffPlanId(null, 88)).toBe(88);
  });

  it('returns null when neither source has a positive plan id', () => {
    expect(resolvePublicPlanHandoffPlanId(null, null)).toBeNull();
    expect(resolvePublicPlanHandoffPlanId(null, 0)).toBeNull();
  });

  it('ignores non-positive pending plan id and falls back to store', () => {
    expect(resolvePublicPlanHandoffPlanId({ planId: 0, at: '2026-01-01' }, 88)).toBe(88);
    expect(resolvePublicPlanHandoffPlanId({ planId: -3, at: '2026-01-01' }, 5)).toBe(5);
  });
});