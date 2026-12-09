import { TestBed } from '@angular/core/testing';
import { vi } from 'vitest';
import { PlanListPresenter } from './plan-list.presenter';
import { PlanListView, PlanListViewState } from '../../components/plans/plan-list.view';
import { PlanListDataDto } from '../../usecase/plans/load-plan-list.dtos';
import { ErrorDto } from '../../domain/shared/error.dto';
import { DeletePlanSuccessDto } from '../../usecase/plans/delete-plan.dtos';
import { DeletionUndoResponse } from '../../domain/shared/deletion-undo-response';
import { PlanListPlan } from '../../domain/plans/plan-list-plan';
import { BACKEND_WARMUP_I18N } from '../../core/backend-warmup/backend-warmup';

describe('PlanListPresenter', () => {
  let presenter: PlanListPresenter;
  let view: PlanListView;
  let lastControl: PlanListViewState | null;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [PlanListPresenter]
    });
    presenter = TestBed.inject(PlanListPresenter);

    lastControl = null;
    view = {
      get control(): PlanListViewState {
        return lastControl ?? {
          loading: true,
          error: null,
          errorIsWarmup: false,
          warmupMessageKey: null,
          plans: [],
          pendingUndoToast: null,
          pendingErrorFlash: null,
          pendingSuccessFlash: null,
          pendingNavigation: null,
          savingPublicPlan: false,
          resolvedHandoffPlanId: null
        };
      },
      set control(value: PlanListViewState) {
        lastControl = value;
      }
    };
    presenter.setView(view);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  describe('LoadPlanListOutputPort', () => {
    it('updates view.control on present(dto)', () => {
      const plans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        },
        {
          id: 2,
          name: 'Plan B',
          status: 'completed',
          farm_id: 2,
          inputGap: { unrecordedCount: 1, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      const dto: PlanListDataDto = { plans, resolvedHandoffPlanId: null };

      presenter.present(dto);

      expect(lastControl).not.toBeNull();
      expect(lastControl!.loading).toBe(false);
      expect(lastControl!.error).toBeNull();
      expect(lastControl!.errorIsWarmup).toBe(false);
      expect(lastControl!.warmupMessageKey).toBeNull();
      expect(lastControl!.plans).toEqual(plans);
    });

    it('sets resolvedHandoffPlanId from PlanListDataDto only', () => {
      const dto: PlanListDataDto = {
        plans: [],
        resolvedHandoffPlanId: 42
      };

      presenter.present(dto);

      expect(lastControl!.resolvedHandoffPlanId).toBe(42);
    });

    it('queues pending error flash and updates view.control on onError(dto)', () => {
      const initialControl: PlanListViewState = {
        loading: true,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };
      lastControl = initialControl;

      const dto: ErrorDto = { message: 'Network error', scope: 'load-plan-list' };

      presenter.onError(dto);

      expect(lastControl!.pendingErrorFlash).toEqual({ type: 'error', text: 'Network error' });
      expect(lastControl).not.toBeNull();
      expect(lastControl!.loading).toBe(false);
      expect(lastControl!.error).toBe('common.api_error.generic');
      expect(lastControl!.errorIsWarmup).toBe(false);
      expect(lastControl!.warmupMessageKey).toBeNull();
      expect(lastControl!.plans).toEqual([]);
    });

    it('sets errorIsWarmup true on warmup load failure for load-plan-list scope', () => {
      const initialControl: PlanListViewState = {
        loading: true,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };
      lastControl = initialControl;

      presenter.onError({
        message: 'Http failure response for https://agrr.local/api/v1/plans: 503 Service Unavailable',
        scope: 'load-plan-list'
      });

      expect(lastControl!.loading).toBe(false);
      expect(lastControl!.error).toBe(BACKEND_WARMUP_I18N.database);
      expect(lastControl!.errorIsWarmup).toBe(true);
      expect(lastControl!.warmupMessageKey).toBe(BACKEND_WARMUP_I18N.database);
    });

    it('does not set error in view.control when scope is not load-plan-list', () => {
      const initialPlans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      const initialControl: PlanListViewState = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: initialPlans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };
      lastControl = initialControl;

      const dto: ErrorDto = { message: 'Delete error', scope: 'delete-plan' };

      presenter.onError(dto);

      expect(lastControl!.pendingErrorFlash).toEqual({ type: 'error', text: 'Delete error' });
      expect(lastControl).not.toBeNull();
      expect(lastControl!.error).toBeNull();
      expect(lastControl!.plans).toEqual(initialPlans);
    });
  });

  describe('SavePublicPlanOutputPort', () => {
    it('queues success flash and navigation on save present', () => {
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: true,
        resolvedHandoffPlanId: null
      };

      presenter.present({
        message: 'Saved',
        cultivation_plan_id: 42,
        plan_reused: false,
        resolvedHandoffPlanId: null
      });

      expect(lastControl!.savingPublicPlan).toBe(false);
      expect(lastControl!.resolvedHandoffPlanId).toBeNull();
      expect(lastControl!.pendingSuccessFlash).toEqual({ type: 'success', text: 'Saved' });
      expect(lastControl!.pendingNavigation).toEqual({ commands: ['/plans', 42] });
    });

    it('omits navigation when save response has no cultivation_plan_id', () => {
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: true,
        resolvedHandoffPlanId: 9
      };

      presenter.present({
        message: 'Saved',
        cultivation_plan_id: undefined,
        plan_reused: false,
        resolvedHandoffPlanId: null
      });

      expect(lastControl!.pendingNavigation).toBeNull();
      expect(lastControl!.resolvedHandoffPlanId).toBeNull();
    });

    it('clears savingPublicPlan on message-only save error', () => {
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: true,
        resolvedHandoffPlanId: 77
      };

      presenter.onError({ message: 'public_plans.errors.save_failed' });

      expect(lastControl!.savingPublicPlan).toBe(false);
      expect(lastControl!.pendingErrorFlash).toEqual({
        type: 'error',
        text: 'public_plans.errors.save_failed'
      });
      expect(lastControl!.resolvedHandoffPlanId).toBe(77);
    });
  });

  describe('DeletePlanOutputPort', () => {
    it('updates view.control on onSuccess(dto) without undo', () => {
      const initialPlans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        },
        {
          id: 2,
          name: 'Plan B',
          status: 'completed',
          farm_id: 2,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: initialPlans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };

      const dto: DeletePlanSuccessDto = { deletedPlanId: 1 };

      presenter.onSuccess(dto);

      expect(lastControl).not.toBeNull();
      expect(lastControl!.plans).toHaveLength(1);
      expect(lastControl!.plans[0].id).toBe(2);
      expect(lastControl!.pendingUndoToast).toBeNull();
    });

    it('queues pending undo toast with refresh callback on onSuccess(dto)', () => {
      const initialPlans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        },
        {
          id: 2,
          name: 'Plan B',
          status: 'completed',
          farm_id: 2,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: initialPlans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };

      const undoResponse: DeletionUndoResponse = {
        undo_token: 'token123',
        toast_message: 'プラン Plan A を削除しました',
        undo_path: '/undo_deletion',
        undo_deadline: '2026-02-03T12:00:00Z',
        resource: 'Plan A',
        resource_dom_id: 'cultivation_plan_1',
        redirect_path: '/plans',
        auto_hide_after: 60000
      };

      const refreshCallback = vi.fn();
      const dto: DeletePlanSuccessDto = {
        deletedPlanId: 1,
        undo: undoResponse,
        refresh: refreshCallback
      };

      presenter.onSuccess(dto);

      expect(lastControl).not.toBeNull();
      expect(lastControl!.plans).toHaveLength(1);
      expect(lastControl!.plans[0].id).toBe(2);
      expect(lastControl!.pendingUndoToast).toEqual({
        message: undoResponse.toast_message,
        undoPath: undoResponse.undo_path,
        undoToken: undoResponse.undo_token,
        onRestored: refreshCallback,
        resourceLabel: undoResponse.resource
      });
    });

    it('does not queue undo toast when undo is missing', () => {
      const initialPlans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: initialPlans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };

      const dto: DeletePlanSuccessDto = {
        deletedPlanId: 1,
        refresh: vi.fn()
      };

      presenter.onSuccess(dto);

      expect(lastControl!.plans).toHaveLength(0);
      expect(lastControl!.pendingUndoToast).toBeNull();
    });

    it('queues undo toast even when refresh callback is missing', () => {
      const initialPlans: PlanListPlan[] = [
        {
          id: 1,
          name: 'Plan A',
          status: 'pending',
          farm_id: 1,
          inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
        }
      ];
      lastControl = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: initialPlans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
          resolvedHandoffPlanId: null
      };

      const undoResponse: DeletionUndoResponse = {
        undo_token: 'token123',
        toast_message: 'Deleted',
        undo_path: '/undo_deletion'
      };

      const dto: DeletePlanSuccessDto = {
        deletedPlanId: 1,
        undo: undoResponse
      };

      presenter.onSuccess(dto);

      expect(lastControl!.plans).toHaveLength(0);
      expect(lastControl!.pendingUndoToast?.message).toBe('Deleted');
      expect(lastControl!.pendingUndoToast?.onRestored).toBeUndefined();
    });
  });
});
