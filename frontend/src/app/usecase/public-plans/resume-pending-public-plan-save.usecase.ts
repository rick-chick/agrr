import { Injectable } from '@angular/core';
import { peekPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';
import { ResumePendingPublicPlanSaveInputDto } from './resume-pending-public-plan-save.dtos';
import { ResumePendingPublicPlanSaveInputPort } from './resume-pending-public-plan-save.input-port';
import { SavePublicPlanUseCase } from './save-public-plan.usecase';

/**
 * Scoped to `PublicPlanResultsComponent` via `PUBLIC_PLAN_RESULTS_PROVIDERS` (not root).
 * `consumed` guarantees at most one auto-save resume per results screen instance,
 * even if `execute` runs again after auth refresh.
 */
@Injectable()
export class ResumePendingPublicPlanSaveUseCase implements ResumePendingPublicPlanSaveInputPort {
  private consumed = false;

  constructor(private readonly savePublicPlanUseCase: SavePublicPlanUseCase) {}

  execute(dto: ResumePendingPublicPlanSaveInputDto): void {
    if (!dto.isLoggedIn || this.consumed) {
      return;
    }
    const pending = peekPendingPublicPlanSave();
    if (!pending) {
      return;
    }
    this.consumed = true;
    this.savePublicPlanUseCase.execute({ planId: pending.planId });
  }
}