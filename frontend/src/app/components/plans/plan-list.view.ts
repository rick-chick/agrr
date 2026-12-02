import { PlanListPlan } from '../../domain/plans/plan-list-plan';
import { PendingUndoToastRequest } from '../../core/view-effects/pending-undo-toast-view.effects';
import { PendingErrorFlashRequest } from '../../core/view-effects/pending-error-flash-view.effects';
import { PendingSuccessFlashRequest } from '../../core/view-effects/pending-success-flash-view.effects';
import { PendingNavigationRequest } from '../../core/view-effects/pending-navigation-view.effects';

export type PlanListViewState = {
  loading: boolean;
  error: string | null;
  errorIsWarmup: boolean;
  warmupMessageKey: string | null;
  plans: PlanListPlan[];
  pendingUndoToast: PendingUndoToastRequest | null;
  pendingErrorFlash: PendingErrorFlashRequest | null;
  pendingSuccessFlash: PendingSuccessFlashRequest | null;
  pendingNavigation: PendingNavigationRequest | null;
  savingPublicPlan: boolean;
  resolvedHandoffPlanId: number | null;
};

export interface PlanListView {
  get control(): PlanListViewState;
  set control(value: PlanListViewState);
}
