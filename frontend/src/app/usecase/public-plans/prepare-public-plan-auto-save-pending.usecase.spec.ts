import { describe, expect, it, afterEach } from 'vitest';
import { PreparePublicPlanAutoSavePendingUseCase } from './prepare-public-plan-auto-save-pending.usecase';

describe('PreparePublicPlanAutoSavePendingUseCase', () => {
  afterEach(() => {
    localStorage.clear();
  });

  it('stores pending plan id when valid', () => {
    const useCase = new PreparePublicPlanAutoSavePendingUseCase();
    expect(useCase.execute(5)).toEqual({ ok: true });
    expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":5');
  });

  it('rejects invalid plan id', () => {
    const useCase = new PreparePublicPlanAutoSavePendingUseCase();
    expect(useCase.execute(0)).toEqual({ ok: false, reason: 'invalid_plan' });
  });

  it('reports storage_unavailable when browser storage cannot persist', () => {
    const originalLocalStorage = globalThis.localStorage;
    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      value: undefined
    });

    const useCase = new PreparePublicPlanAutoSavePendingUseCase();
    expect(useCase.execute(5)).toEqual({ ok: false, reason: 'storage_unavailable' });

    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      value: originalLocalStorage
    });
  });
});