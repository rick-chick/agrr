import { Injectable } from '@angular/core';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';
import { LoadPublicPlanTaskSchedulePreviewOutputPort } from '../../usecase/public-plans/load-public-plan-task-schedule-preview.output-port';
import {
  PublicPlanTaskSchedulePreviewView,
  PublicPlanTaskSchedulePreviewViewBinder
} from '../../components/public-plans/public-plan-task-schedule-preview.view';

@Injectable()
export class PublicPlanTaskSchedulePreviewPresenter
  implements LoadPublicPlanTaskSchedulePreviewOutputPort, PublicPlanTaskSchedulePreviewViewBinder
{
  private view: PublicPlanTaskSchedulePreviewView | null = null;

  setView(view: PublicPlanTaskSchedulePreviewView): void {
    this.view = view;
  }

  present(preview: PublicPlanTaskSchedulePreview): void {
    this.view?.setPreviewError(null);
    this.view?.setPreview(preview);
  }

  onError(message: string): void {
    this.view?.setPreview(null);
    this.view?.setPreviewError(message);
  }

  onEmpty(): void {
    this.view?.setPreview(null);
    this.view?.setPreviewError(null);
  }
}