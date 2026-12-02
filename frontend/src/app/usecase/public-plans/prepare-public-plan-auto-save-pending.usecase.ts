import { Injectable } from '@angular/core';
import { setPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';

export type PreparePublicPlanAutoSavePendingResult =
  | { ok: true }
  | { ok: false; reason: 'invalid_plan' | 'storage_unavailable' };

@Injectable()
export class PreparePublicPlanAutoSavePendingUseCase {
  execute(planId: number): PreparePublicPlanAutoSavePendingResult {
    if (!planId || planId <= 0) {
      return { ok: false, reason: 'invalid_plan' };
    }
    if (!setPendingPublicPlanSave(planId)) {
      return { ok: false, reason: 'storage_unavailable' };
    }
    return { ok: true };
  }
}