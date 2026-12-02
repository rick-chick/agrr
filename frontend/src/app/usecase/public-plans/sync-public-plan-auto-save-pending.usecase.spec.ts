import { describe, expect, it, vi } from 'vitest';
import { SyncPublicPlanAutoSavePendingUseCase } from './sync-public-plan-auto-save-pending.usecase';
import { SyncPublicPlanAutoSavePendingOutputPort } from './sync-public-plan-auto-save-pending.output-port';

describe('SyncPublicPlanAutoSavePendingUseCase', () => {
  it('reports active when logged in with matching pending plan', () => {
    const presentActive = vi.fn();
    const output: SyncPublicPlanAutoSavePendingOutputPort = { presentActive };
    localStorage.setItem(
      'agrr_pending_public_plan_save',
      JSON.stringify({ planId: 3, at: new Date().toISOString() })
    );

    const useCase = new SyncPublicPlanAutoSavePendingUseCase(output);
    useCase.execute({ planId: 3, isLoggedIn: true });

    expect(presentActive).toHaveBeenCalledWith(true);
  });
});