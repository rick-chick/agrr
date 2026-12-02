import { Injectable, inject } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';
import { PublicPlanResultsView } from '../../components/public-plans/public-plan-results.view';
import { LoadPublicPlanResultsOutputPort } from '../../usecase/public-plans/load-public-plan-results.output-port';
import { SavePublicPlanOutputPort } from '../../usecase/public-plans/save-public-plan.output-port';
import { CultivationPlanData } from '../../domain/plans/cultivation-plan-data';
import { ErrorDto } from '../../domain/shared/error.dto';
import { pendingErrorFlashFromError } from '../../core/view-effects/pending-error-flash-presenter.helpers';
import { pendingSuccessFlashFromText } from '../../core/view-effects/pending-success-flash-presenter.helpers';
import { InitiatePublicPlanSaveOutputPort } from '../../usecase/public-plans/initiate-public-plan-save.output-port';
import { SignInModalViewState } from '../../components/public-plans/public-plan-results.view';

const closedSignInModal = (): SignInModalViewState => ({
  open: false,
  contextTitle: '',
  contextDescription: '',
  returnToUrl: ''
});

@Injectable()
export class PublicPlanResultsPresenter
  implements LoadPublicPlanResultsOutputPort, SavePublicPlanOutputPort, InitiatePublicPlanSaveOutputPort
{
  private readonly translate = inject(TranslateService);

  private view: PublicPlanResultsView | null = null;

  setView(view: PublicPlanResultsView): void {
    this.view = view;
  }

  present(
    dto:
      | CultivationPlanData
      | { message: string; cultivation_plan_id?: number; plan_reused?: boolean }
  ): void {
    if ('message' in dto && !('plan' in dto)) {
      if (!this.view) throw new Error('Presenter: view not set');
      this.view.control = {
        ...this.view.control,
        pendingErrorFlash: null,
        pendingSuccessFlash: pendingSuccessFlashFromText(dto.message),
        pendingNavigation: null,
        savedPrivatePlanId: dto.cultivation_plan_id ?? null,
        signInModal: closedSignInModal()
      };
      return;
    }
    if (!this.view) throw new Error('Presenter: view not set');
    this.view.control = {
      ...this.view.control,
      loading: false,
      error: null,
      data: dto as CultivationPlanData,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      signInModal: closedSignInModal()
    };
  }

  presentSignInRequired(dto: { returnToUrl: string }): void {
    if (!this.view) throw new Error('Presenter: view not set');
    this.view.control = {
      ...this.view.control,
      signInModal: {
        open: true,
        contextTitle: this.translate.instant('public_plans.results.sign_in_modal.save_plan_title'),
        contextDescription: this.translate.instant(
          'public_plans.results.sign_in_modal.save_plan_description'
        ),
        returnToUrl: dto.returnToUrl
      }
    };
  }

  presentError(dto: { message: string }): void {
    if (!this.view) throw new Error('Presenter: view not set');
    this.view.control = {
      ...this.view.control,
      pendingErrorFlash: { type: 'error', text: dto.message }
    };
  }

  onError(dto: ErrorDto | { message: string }): void {
    if (!this.view) {
      return;
    }
    const pendingErrorFlash = pendingErrorFlashFromError(dto);
    // 保存失敗時はガントを維持（読み込み失敗のみ全画面エラー）
    if (this.view.control.data) {
      this.view.control = {
        ...this.view.control,
        loading: false,
        pendingSuccessFlash: null,
        pendingErrorFlash
      };
      return;
    }
    this.view.control = {
      ...this.view.control,
      loading: false,
      error: dto.message,
      data: null,
      pendingSuccessFlash: null,
      pendingErrorFlash: null
    };
  }
}
