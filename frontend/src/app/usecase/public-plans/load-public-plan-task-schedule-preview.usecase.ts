import { Inject, Injectable } from '@angular/core';
import { apiErrorI18nKey } from '../../core/api-error-i18n-key';
import { PUBLIC_PLAN_GATEWAY, PublicPlanGateway } from './public-plan-gateway';
import { LoadPublicPlanTaskSchedulePreviewInputDto } from './load-public-plan-task-schedule-preview.dtos';
import { LoadPublicPlanTaskSchedulePreviewInputPort } from './load-public-plan-task-schedule-preview.input-port';
import {
  LOAD_PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_OUTPUT_PORT,
  LoadPublicPlanTaskSchedulePreviewOutputPort
} from './load-public-plan-task-schedule-preview.output-port';

@Injectable()
export class LoadPublicPlanTaskSchedulePreviewUseCase
  implements LoadPublicPlanTaskSchedulePreviewInputPort
{
  constructor(
    @Inject(LOAD_PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_OUTPUT_PORT)
    private readonly outputPort: LoadPublicPlanTaskSchedulePreviewOutputPort,
    @Inject(PUBLIC_PLAN_GATEWAY) private readonly gateway: PublicPlanGateway
  ) {}

  execute(dto: LoadPublicPlanTaskSchedulePreviewInputDto): void {
    this.gateway.getTaskSchedulePreview(dto.planId).subscribe({
      next: (preview) => {
        if (preview.total_count === 0) {
          this.outputPort.onEmpty();
          return;
        }
        this.outputPort.present(preview);
      },
      error: (err: unknown) => this.outputPort.onError(apiErrorI18nKey(err))
    });
  }
}