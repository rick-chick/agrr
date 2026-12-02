import { InjectionToken } from '@angular/core';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';

export interface LoadPublicPlanTaskSchedulePreviewOutputPort {
  present(preview: PublicPlanTaskSchedulePreview): void;
  onError(message: string): void;
  onEmpty(): void;
}

export const LOAD_PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_OUTPUT_PORT =
  new InjectionToken<LoadPublicPlanTaskSchedulePreviewOutputPort>(
    'LOAD_PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_OUTPUT_PORT'
  );