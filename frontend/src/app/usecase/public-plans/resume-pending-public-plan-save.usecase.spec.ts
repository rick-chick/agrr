import { describe, expect, it, vi } from 'vitest';
import { ResumePendingPublicPlanSaveUseCase } from './resume-pending-public-plan-save.usecase';
import { SavePublicPlanUseCase } from './save-public-plan.usecase';

describe('ResumePendingPublicPlanSaveUseCase', () => {
  afterEach(() => {
    localStorage.clear();
  });

  it('runs save once when pending exists after login', () => {
    const saveExecute = vi.fn();
    const saveUseCase = { execute: saveExecute } as unknown as SavePublicPlanUseCase;
    localStorage.setItem(
      'agrr_pending_public_plan_save',
      JSON.stringify({ planId: 77, at: new Date().toISOString() })
    );

    const useCase = new ResumePendingPublicPlanSaveUseCase(saveUseCase);
    useCase.execute({ isLoggedIn: true });
    useCase.execute({ isLoggedIn: true });

    expect(saveExecute).toHaveBeenCalledTimes(1);
    expect(saveExecute).toHaveBeenCalledWith({ planId: 77 });
  });
});