import { Inject, Injectable } from '@angular/core';
import { isPublicPlanAutoSavePendingActive } from '../../domain/public-plans/is-public-plan-auto-save-pending-active';
import { peekPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';
import { SyncPublicPlanAutoSavePendingInputDto } from './sync-public-plan-auto-save-pending.dtos';
import {
  SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT,
  SyncPublicPlanAutoSavePendingOutputPort
} from './sync-public-plan-auto-save-pending.output-port';

@Injectable()
export class SyncPublicPlanAutoSavePendingUseCase {
  constructor(
    @Inject(SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT)
    private readonly outputPort: SyncPublicPlanAutoSavePendingOutputPort
  ) {}

  execute(dto: SyncPublicPlanAutoSavePendingInputDto): void {
    const pending = peekPendingPublicPlanSave();
    const active = isPublicPlanAutoSavePendingActive(dto.isLoggedIn, dto.planId, pending);
    this.outputPort.presentActive(active);
  }
}