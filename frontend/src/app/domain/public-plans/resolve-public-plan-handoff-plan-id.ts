import type { PendingPublicPlanSave } from './pending-public-plan-save';

export function resolvePublicPlanHandoffPlanId(
  pending: PendingPublicPlanSave | null,
  storePlanId: number | null | undefined
): number | null {
  if (pending?.planId && pending.planId > 0) {
    return pending.planId;
  }
  if (storePlanId != null && storePlanId > 0) {
    return storePlanId;
  }
  return null;
}