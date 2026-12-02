import { PlanListPlan } from '../../domain/plans/plan-list-plan';

export interface PlanListDataDto {
  plans: PlanListPlan[];
  resolvedHandoffPlanId: number | null;
}
