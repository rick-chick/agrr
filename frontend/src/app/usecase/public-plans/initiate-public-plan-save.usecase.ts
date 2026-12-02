import { Inject, Injectable } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';
import { setPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';
import { InitiatePublicPlanSaveInputDto } from './initiate-public-plan-save.dtos';
import { InitiatePublicPlanSaveInputPort } from './initiate-public-plan-save.input-port';
import {
  INITIATE_PUBLIC_PLAN_SAVE_OUTPUT_PORT,
  InitiatePublicPlanSaveOutputPort
} from './initiate-public-plan-save.output-port';
import { SavePublicPlanUseCase } from './save-public-plan.usecase';

@Injectable()
export class InitiatePublicPlanSaveUseCase implements InitiatePublicPlanSaveInputPort {
  constructor(
    @Inject(INITIATE_PUBLIC_PLAN_SAVE_OUTPUT_PORT)
    private readonly outputPort: InitiatePublicPlanSaveOutputPort,
    private readonly savePublicPlanUseCase: SavePublicPlanUseCase,
    private readonly translate: TranslateService
  ) {}

  execute(dto: InitiatePublicPlanSaveInputDto): void {
    if (!dto.planId || dto.planId <= 0) {
      this.outputPort.presentError({
        message: this.translate.instant('public_plans.errors.restart')
      });
      return;
    }

    if (dto.isLoggedIn) {
      this.savePublicPlanUseCase.execute({ planId: dto.planId });
      return;
    }

    if (!setPendingPublicPlanSave(dto.planId)) {
      this.outputPort.presentError({
        message: this.translate.instant('public_plans.errors.storage_unavailable')
      });
      return;
    }

    this.outputPort.presentSignInRequired({ returnToUrl: dto.returnToUrl ?? '' });
  }
}