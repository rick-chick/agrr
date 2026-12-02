import { InjectionToken } from '@angular/core';

export interface SyncPublicPlanAutoSavePendingOutputPort {
  presentActive(active: boolean): void;
}

export const SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT =
  new InjectionToken<SyncPublicPlanAutoSavePendingOutputPort>(
    'SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT'
  );