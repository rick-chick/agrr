import {
  ChangeDetectorRef,
  Component,
  EventEmitter,
  Input,
  OnChanges,
  OnInit,
  Output,
  SimpleChanges,
  inject
} from '@angular/core';
import { CommonModule } from '@angular/common';
import { TranslateModule } from '@ngx-translate/core';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';
import { LoadPublicPlanTaskSchedulePreviewUseCase } from '../../usecase/public-plans/load-public-plan-task-schedule-preview.usecase';
import {
  PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER,
  PublicPlanTaskSchedulePreviewView
} from './public-plan-task-schedule-preview.view';

@Component({
  selector: 'app-public-plan-task-schedule-preview',
  standalone: true,
  imports: [CommonModule, TranslateModule],
  template: `
    @if (errorKey) {
      <p class="error-message public-plan-task-schedule-preview__error" role="alert">
        {{ errorKey | translate }}
      </p>
    } @else if (preview) {
      <section
        class="public-plan-task-schedule-preview"
        aria-labelledby="public-plan-task-schedule-preview-heading"
      >
        <h2 id="public-plan-task-schedule-preview-heading" class="public-plan-task-schedule-preview__title">
          {{ 'public_plans.results.task_schedule_preview.title' | translate }}
        </h2>
        <p class="public-plan-task-schedule-preview__lead">
          {{ 'public_plans.results.task_schedule_preview.lead' | translate }}
        </p>
        <ul class="public-plan-task-schedule-preview__list" role="list">
          @for (item of preview.items; track $index) {
            <li class="public-plan-task-schedule-preview__item">
              <span class="public-plan-task-schedule-preview__date">{{ item.scheduled_date }}</span>
              <span class="public-plan-task-schedule-preview__meta">
                {{ item.crop_name }} · {{ item.task_name }}
              </span>
            </li>
          }
          @if (preview.remaining_count > 0) {
            <li
              class="public-plan-task-schedule-preview__item public-plan-task-schedule-preview__item--locked"
              aria-hidden="true"
            >
              <span class="public-plan-task-schedule-preview__date">···</span>
              <span class="public-plan-task-schedule-preview__meta">
                {{ 'public_plans.results.task_schedule_preview.locked_placeholder' | translate }}
              </span>
            </li>
          }
        </ul>
        <div class="public-plan-task-schedule-preview__more">
          <p>
            {{
              'public_plans.results.task_schedule_preview.remaining'
                | translate: { count: preview.total_count }
            }}
          </p>
          <button
            type="button"
            class="btn btn-primary public-plan-task-schedule-preview__cta"
            (click)="saveRequest.emit()"
          >
            {{ 'public_plans.results.task_schedule_preview.cta' | translate }}
          </button>
        </div>
      </section>
    }
  `,
  styleUrls: ['./public-plan-task-schedule-preview.component.css']
})
export class PublicPlanTaskSchedulePreviewComponent
  implements OnInit, OnChanges, PublicPlanTaskSchedulePreviewView
{
  private readonly useCase = inject(LoadPublicPlanTaskSchedulePreviewUseCase);
  private readonly viewBinder = inject(PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER);
  private readonly cdr = inject(ChangeDetectorRef);

  @Input({ required: true }) planId!: number;
  @Input() reloadToken = 0;
  @Output() readonly saveRequest = new EventEmitter<void>();

  preview: PublicPlanTaskSchedulePreview | null = null;
  errorKey: string | null = null;
  private initialized = false;

  ngOnInit(): void {
    this.viewBinder.setView(this);
    this.initialized = true;
    if (this.planId > 0) {
      this.load();
    }
  }

  ngOnChanges(changes: SimpleChanges): void {
    if (!this.initialized) {
      return;
    }
    if ((changes['planId'] || changes['reloadToken']) && this.planId > 0) {
      this.load();
    }
  }

  setPreview(preview: PublicPlanTaskSchedulePreview | null): void {
    this.preview = preview;
    this.cdr.markForCheck();
  }

  setPreviewError(messageKey: string | null): void {
    this.errorKey = messageKey;
    this.cdr.markForCheck();
  }

  private load(): void {
    this.useCase.execute({ planId: this.planId });
  }
}
