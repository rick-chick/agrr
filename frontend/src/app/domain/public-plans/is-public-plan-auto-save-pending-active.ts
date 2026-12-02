import type { PendingPublicPlanSave } from './pending-public-plan-save';

export function isPublicPlanAutoSavePendingActive(
  isLoggedIn: boolean,
  planId: number,
  pending: PendingPublicPlanSave | null
): boolean {
  return isLoggedIn && !!pending && pending.planId === planId;
}