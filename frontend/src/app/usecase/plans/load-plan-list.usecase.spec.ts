import { of } from 'rxjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PlanVsActualSummary } from '../../domain/plans/plan-vs-actual-summary';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import {
  clearPendingPublicPlanSave,
  setPendingPublicPlanSave
} from '../../services/public-plans/pending-public-plan-save';
import { LoadPlanListUseCase } from './load-plan-list.usecase';
import { LoadPlanListOutputPort } from './load-plan-list.output-port';
import { PlanGateway } from './plan-gateway';

describe('LoadPlanListUseCase', () => {
  beforeEach(() => {
    clearPendingPublicPlanSave();
    sessionStorage.clear();
  });

  afterEach(() => {
    clearPendingPublicPlanSave();
    sessionStorage.clear();
  });

  it('presents plans with input gap summaries from parallel fetches', async () => {
    const summary: PlanVsActualSummary = {
      plan_id: 1,
      unrecorded_count: 2,
      categories: [],
      top_variance_items: [],
      action_required_items: [
        {
          item_id: 10,
          field_cultivation_id: 1,
          category: 'general',
          name: 'Task',
          scheduled_date: '2026-06-01',
          actual_date: '2026-06-04',
          delta_days: 3,
          gdd_trigger: null,
          gdd_at_actual: null,
          gdd_delta: null,
          exceedance_kind: 'days'
        }
      ]
    };

    const planGateway: PlanGateway = {
      listPlans: () => of([{ id: 1, name: 'Plan A', status: 'active', farm_id: 3 }]),
      fetchPlan: () => of({} as never),
      fetchPlanData: () => of({} as never),
      getPublicPlanData: () => of({} as never),
      getTaskSchedule: () => of({ fields: [] } as never),
      getPlanVsActualSummary: () => of(summary),
      getWeatherRescheduleProposals: () => of([]),
      previewWeatherRescheduleProposal: () => of({} as never),
      getVarianceLearning: () => of({} as never),
      importVarianceLearning: () => of({} as never),
      patchVarianceLearningProposalProgress: () => of({} as never),
      reoptimizeVarianceLearning: () => of({ success: true, plan_id: 0, optimization_enqueued: true }),
      regenerateTaskSchedule: () => of(undefined),
      createTaskScheduleItem: () => of({} as never),
      updateTaskScheduleItem: () => of({} as never),
      deletePlan: () => of({} as never)
    };

    const present = vi.fn();
    const outputPort: LoadPlanListOutputPort = {
      present,
      onError: vi.fn()
    };

    const publicPlanStore = { state: { planId: 88 } } as Pick<PublicPlanStore, 'state'>;

    const useCase = new LoadPlanListUseCase(
      outputPort,
      planGateway,
      publicPlanStore as PublicPlanStore
    );
    useCase.execute();

    await vi.waitFor(() => expect(present).toHaveBeenCalled());

    expect(present).toHaveBeenCalledWith({
      plans: [
        {
          id: 1,
          name: 'Plan A',
          status: 'active',
          farm_id: 3,
          inputGap: { unrecordedCount: 2, actionRequiredCount: 1, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ],
      resolvedHandoffPlanId: 88
    });
  });

  it('presents empty plans without fetching summaries', async () => {
    const getPlanVsActualSummary = vi.fn();
    const present = vi.fn();
    const planGateway: PlanGateway = {
      listPlans: () => of([]),
      fetchPlan: () => of({} as never),
      fetchPlanData: () => of({} as never),
      getPublicPlanData: () => of({} as never),
      getTaskSchedule: () => of({ fields: [] } as never),
      getPlanVsActualSummary,
      getWeatherRescheduleProposals: () => of([]),
      previewWeatherRescheduleProposal: () => of({} as never),
      getVarianceLearning: () => of({} as never),
      importVarianceLearning: () => of({} as never),
      patchVarianceLearningProposalProgress: () => of({} as never),
      reoptimizeVarianceLearning: () => of({ success: true, plan_id: 0, optimization_enqueued: true }),
      regenerateTaskSchedule: () => of(undefined),
      createTaskScheduleItem: () => of({} as never),
      updateTaskScheduleItem: () => of({} as never),
      deletePlan: () => of({} as never)
    };

    const publicPlanStore = { state: { planId: null } } as Pick<PublicPlanStore, 'state'>;

    const useCase = new LoadPlanListUseCase(
      { present, onError: vi.fn() },
      planGateway,
      publicPlanStore as PublicPlanStore
    );
    useCase.execute();

    await vi.waitFor(() => expect(present).toHaveBeenCalled());
    expect(getPlanVsActualSummary).not.toHaveBeenCalled();
    expect(present).toHaveBeenCalledWith({ plans: [], resolvedHandoffPlanId: null });
  });

  it('prefers pending public plan save over store planId for handoff', async () => {
    const present = vi.fn();
    const planGateway: PlanGateway = {
      listPlans: () => of([]),
      fetchPlan: () => of({} as never),
      fetchPlanData: () => of({} as never),
      getPublicPlanData: () => of({} as never),
      getTaskSchedule: () => of({ fields: [] } as never),
      getPlanVsActualSummary: () => of({} as never),
      getWeatherRescheduleProposals: () => of([]),
      previewWeatherRescheduleProposal: () => of({} as never),
      getVarianceLearning: () => of({} as never),
      importVarianceLearning: () => of({} as never),
      patchVarianceLearningProposalProgress: () => of({} as never),
      reoptimizeVarianceLearning: () => of({ success: true, plan_id: 0, optimization_enqueued: true }),
      regenerateTaskSchedule: () => of(undefined),
      createTaskScheduleItem: () => of({} as never),
      updateTaskScheduleItem: () => of({} as never),
      deletePlan: () => of({} as never)
    };

    setPendingPublicPlanSave(12);
    const publicPlanStore = { state: { planId: 88 } } as Pick<PublicPlanStore, 'state'>;

    const useCase = new LoadPlanListUseCase(
      { present, onError: vi.fn() },
      planGateway,
      publicPlanStore as PublicPlanStore
    );
    useCase.execute();

    await vi.waitFor(() => expect(present).toHaveBeenCalled());
    expect(present).toHaveBeenCalledWith({ plans: [], resolvedHandoffPlanId: 12 });
  });
});
