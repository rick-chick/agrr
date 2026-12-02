import { Injectable } from '@angular/core';
import { ErrorDto } from '../../domain/shared/error.dto';
import { PlanListView } from '../../components/plans/plan-list.view';
import { LoadPlanListOutputPort } from '../../usecase/plans/load-plan-list.output-port';
import { PlanListDataDto } from '../../usecase/plans/load-plan-list.dtos';
import { DeletePlanOutputPort } from '../../usecase/plans/delete-plan.output-port';
import { DeletePlanSuccessDto } from '../../usecase/plans/delete-plan.dtos';
import { PendingUndoToastRequest } from '../../core/view-effects/pending-undo-toast-view.effects';
import { pendingUndoToastFromDeletion } from '../../core/view-effects/pending-undo-toast-presenter.helpers';
import { pendingErrorFlashFromError } from '../../core/view-effects/pending-error-flash-presenter.helpers';
import { masterLoadErrorFromDto } from '../masters/master-load-error-presenter.helpers';
import { SavePublicPlanOutputPort } from '../../usecase/public-plans/save-public-plan.output-port';
import { pendingSuccessFlashFromText } from '../../core/view-effects/pending-success-flash-presenter.helpers';
import { markPlanPostSaveOnboardingPending } from '../../domain/plans/plan-post-save-onboarding';
import { clearPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';

@Injectable()
export class PlanListPresenter
  implements LoadPlanListOutputPort, DeletePlanOutputPort, SavePublicPlanOutputPort
{
  private view: PlanListView | null = null;

  setView(view: PlanListView): void {
    this.view = view;
  }

  present(
    dto:
      | PlanListDataDto
      | { message: string; cultivation_plan_id?: number; plan_reused?: boolean }
  ): void {
    if ('message' in dto && !('plans' in dto)) {
      if (!this.view) throw new Error('Presenter: view not set');
      this.view.control = {
        ...this.view.control,
        savingPublicPlan: false,
        pendingErrorFlash: null,
        pendingSuccessFlash: pendingSuccessFlashFromText(dto.message),
        pendingNavigation: dto.cultivation_plan_id
          ? { commands: ['/plans', dto.cultivation_plan_id] }
          : null
      };
      if (dto.cultivation_plan_id) {
        markPlanPostSaveOnboardingPending(dto.cultivation_plan_id);
      }
      clearPendingPublicPlanSave();
      return;
    }
    if (!this.view) throw new Error('Presenter: view not set');
    const listDto = dto as PlanListDataDto;
    this.view.control = {
      loading: false,
      error: null,
      errorIsWarmup: false,
      warmupMessageKey: null,
      plans: listDto.plans,
      pendingUndoToast: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null,
      savingPublicPlan: false
    };
  }

  onError(dto: ErrorDto | { message: string }): void {
    if ('message' in dto && !('scope' in dto)) {
      if (!this.view) throw new Error('Presenter: view not set');
      this.view.control = {
        ...this.view.control,
        savingPublicPlan: false,
        pendingSuccessFlash: null,
        pendingErrorFlash: { type: 'error', text: dto.message }
      };
      return;
    }
    if (!this.view) throw new Error('Presenter: view not set');
    if (dto.scope === 'load-plan-list') {
      const { errorKey, isWarmupError } = masterLoadErrorFromDto(dto);
      this.view.control = {
        ...this.view.control,
        loading: false,
        error: errorKey,
        errorIsWarmup: isWarmupError,
        warmupMessageKey: isWarmupError ? errorKey : null,
        pendingErrorFlash: pendingErrorFlashFromError(dto)
      };
      return;
    }
    this.view.control = {
      ...this.view.control,
      loading: false,
      error: null,
      errorIsWarmup: false,
      warmupMessageKey: null,
      pendingErrorFlash: pendingErrorFlashFromError(dto)
    };
  }

  onSuccess(dto: DeletePlanSuccessDto): void {
    if (!this.view) throw new Error('Presenter: view not set');
    const prev = this.view.control;
    const nextControl = {
      ...prev,
      plans: prev.plans.filter((plan) => plan.id !== dto.deletedPlanId),
      pendingUndoToast: null as PendingUndoToastRequest | null
    };
    if (dto.undo) {
      nextControl.pendingUndoToast = pendingUndoToastFromDeletion(dto.undo, dto.refresh);
    }
    this.view.control = nextControl;
  }
}
