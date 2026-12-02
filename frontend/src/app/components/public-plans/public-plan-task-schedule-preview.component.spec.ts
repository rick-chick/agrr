import { ComponentFixture, TestBed } from '@angular/core/testing';
import { SimpleChange } from '@angular/core';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PublicPlanTaskSchedulePreviewComponent } from './public-plan-task-schedule-preview.component';
import { LoadPublicPlanTaskSchedulePreviewUseCase } from '../../usecase/public-plans/load-public-plan-task-schedule-preview.usecase';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';
import {
  PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER,
  PublicPlanTaskSchedulePreviewViewBinder
} from './public-plan-task-schedule-preview.view';

describe('PublicPlanTaskSchedulePreviewComponent', () => {
  let fixture: ComponentFixture<PublicPlanTaskSchedulePreviewComponent>;
  let component: PublicPlanTaskSchedulePreviewComponent;
  let mockUseCase: { execute: ReturnType<typeof vi.fn> };
  let viewBinder: PublicPlanTaskSchedulePreviewViewBinder;

  beforeEach(async () => {
    mockUseCase = { execute: vi.fn() };
    viewBinder = { setView: vi.fn() };

    await TestBed.configureTestingModule({
      imports: [PublicPlanTaskSchedulePreviewComponent, TranslateModule.forRoot()],
      providers: [
        { provide: LoadPublicPlanTaskSchedulePreviewUseCase, useValue: mockUseCase },
        { provide: PUBLIC_PLAN_TASK_SCHEDULE_PREVIEW_VIEW_BINDER, useValue: viewBinder }
      ]
    }).compileComponents();

    const translate = TestBed.inject(TranslateService);
    translate.setDefaultLang('ja');
    translate.use('ja');
    translate.setTranslation('ja', {
      'public_plans.results.task_schedule_preview.title': '作業予定のプレビュー',
      'public_plans.results.task_schedule_preview.lead': '一部を表示しています。',
      'public_plans.results.task_schedule_preview.remaining': '全 {{count}} 件の作業予定と記録を使う',
      'public_plans.results.task_schedule_preview.cta': '無料でマイプランに保存',
      'public_plans.results.task_schedule_preview.locked_placeholder': '保存後に全件表示',
      'common.api_error.not_found': 'リソースが見つかりません'
    });

    fixture = TestBed.createComponent(PublicPlanTaskSchedulePreviewComponent);
    component = fixture.componentInstance;
  });

  it('executes load use case only once on initial mount even when ngOnChanges precedes ngOnInit', () => {
    fixture.componentRef.setInput('planId', 42);
    fixture.detectChanges();

    expect(mockUseCase.execute).toHaveBeenCalledTimes(1);
    expect(mockUseCase.execute).toHaveBeenCalledWith({ planId: 42 });
  });

  it('reloads when reloadToken changes after init', () => {
    fixture.componentRef.setInput('planId', 42);
    fixture.detectChanges();
    expect(mockUseCase.execute).toHaveBeenCalledTimes(1);

    component.reloadToken = 1;
    component.ngOnChanges({ reloadToken: new SimpleChange(0, 1, false) });

    expect(mockUseCase.execute).toHaveBeenCalledTimes(2);
    expect(mockUseCase.execute).toHaveBeenLastCalledWith({ planId: 42 });
  });

  it('renders items (including duplicate date+task names across crops), locked placeholder, and emits saveRequest', () => {
    const preview: PublicPlanTaskSchedulePreview = {
      items: [
        { scheduled_date: '2026-06-01', task_name: '追肥', crop_name: 'トマト', category: 'fertilizer' },
        { scheduled_date: '2026-06-01', task_name: '追肥', crop_name: 'ナス', category: 'fertilizer' }
      ],
      total_count: 5,
      remaining_count: 3,
      task_schedule_sync_state: 'ready'
    };

    const saveSpy = vi.fn();
    component.saveRequest.subscribe(saveSpy);

    fixture.componentRef.setInput('planId', 42);
    fixture.detectChanges();

    const view = vi.mocked(viewBinder.setView).mock.calls[0]?.[0];
    expect(view).toBe(component);
    view!.setPreview(preview);
    fixture.detectChanges();

    const items = fixture.nativeElement.querySelectorAll('.public-plan-task-schedule-preview__item');
    expect(items.length).toBe(3); // 2 preview items + 1 locked placeholder
    expect(fixture.nativeElement.textContent).toContain('トマト · 追肥');
    expect(fixture.nativeElement.textContent).toContain('ナス · 追肥');
    expect(fixture.nativeElement.textContent).toContain('全 5 件の作業予定と記録を使う');

    const cta = fixture.nativeElement.querySelector(
      '.public-plan-task-schedule-preview__cta'
    ) as HTMLButtonElement;
    cta.click();
    expect(saveSpy).toHaveBeenCalledTimes(1);
  });

  it('shows translated error and hides preview block when setPreviewError is set', () => {
    fixture.componentRef.setInput('planId', 42);
    fixture.detectChanges();

    const view = vi.mocked(viewBinder.setView).mock.calls[0]?.[0];
    view!.setPreviewError('common.api_error.not_found');
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelector('.public-plan-task-schedule-preview')).toBeNull();
    expect(fixture.nativeElement.querySelector('[role="alert"]')?.textContent).toContain(
      'リソースが見つかりません'
    );
  });
});
