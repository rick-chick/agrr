import { InjectionToken } from '@angular/core';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';

export interface PublicPlanTaskSchedulePreviewView {
  setPreview(preview: PublicPlanTaskSchedulePreview | null): void;
  /** i18n key for load failure; `null` when no error (empty preview is not an error). */
  setPreviewError(messageKey: string | null): void;
}

export interface PublicPlanTaskSchedulePreviewViewBinder {
  setView(view: PublicPlanTaskSchedulePreviewView): void;
}

export const PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER =
  new InjectionToken<PublicPlanTaskSchedulePreviewViewBinder>(
    'PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER'
  );