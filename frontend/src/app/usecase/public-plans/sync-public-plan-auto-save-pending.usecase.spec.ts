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

  it('reports inactive for guests even when pending plan matches', () => {
    const presentActive = vi.fn();
    localStorage.setItem(
      'agrr_pending_public_plan_save',
      JSON.stringify({ planId: 3, at: new Date().toISOString() })
    );

    const useCase = new SyncPublicPlanAutoSavePendingUseCase({ presentActive });
    useCase.execute({ planId: 3, isLoggedIn: false });

    expect(presentActive).toHaveBeenCalledWith(false);
  });

  it('reports inactive when pending plan id does not match current plan', () => {
    const presentActive = vi.fn();
    localStorage.setItem(
      'agrr_pending_public_plan_save',
      JSON.stringify({ planId: 9, at: new Date().toISOString() })
    );

    const useCase = new SyncPublicPlanAutoSavePendingUseCase({ presentActive });
    useCase.execute({ planId: 3, isLoggedIn: true });

    expect(presentActive).toHaveBeenCalledWith(false);
  });

  it('reports inactive when no pending save is stored', () => {
    const presentActive = vi.fn();
    localStorage.clear();

    const useCase = new SyncPublicPlanAutoSavePendingUseCase({ presentActive });
    useCase.execute({ planId: 3, isLoggedIn: true });

    expect(presentActive).toHaveBeenCalledWith(false);
  });
});