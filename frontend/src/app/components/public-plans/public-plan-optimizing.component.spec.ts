import { ChangeDetectorRef } from '@angular/core';
import { By } from '@angular/platform-browser';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { ActivatedRoute, provideRouter } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { vi } from 'vitest';
import { PublicPlanOptimizingComponent } from './public-plan-optimizing.component';
import { PublicPlanOptimizingViewState } from './public-plan-optimizing.view';
import { SubscribePublicPlanOptimizationUseCase } from '../../usecase/public-plans/subscribe-public-plan-optimization.usecase';
import { PreparePublicPlanAutoSavePendingUseCase } from '../../usecase/public-plans/prepare-public-plan-auto-save-pending.usecase';
import { SyncPublicPlanAutoSavePendingUseCase } from '../../usecase/public-plans/sync-public-plan-auto-save-pending.usecase';
import { SUBSCRIBE_PUBLIC_PLAN_OPTIMIZATION_OUTPUT_PORT } from '../../usecase/public-plans/subscribe-public-plan-optimization.output-port';
import { SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT } from '../../usecase/public-plans/sync-public-plan-auto-save-pending.output-port';
import { PublicPlanOptimizingPresenter } from '../../usecase/public-plans/public-plan-optimizing.providers';
import { SignInContextModalHostComponent } from '../shared/sign-in-context-modal/sign-in-context-modal-host.component';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { UxAnalyticsService } from '../../services/ux-analytics.service';
import { AuthService } from '../../services/auth.service';
import { of } from 'rxjs';
import {
  clearPendingPublicPlanSave,
  setPendingPublicPlanSave
} from '../../services/public-plans/pending-public-plan-save';

describe('PublicPlanOptimizingComponent', () => {
  let fixture: ComponentFixture<PublicPlanOptimizingComponent>;
  let component: PublicPlanOptimizingComponent;
  let mockSubscribeUseCase: { execute: ReturnType<typeof vi.fn>; unsubscribe: ReturnType<typeof vi.fn> };
  let mockPrepareUseCase: { execute: ReturnType<typeof vi.fn> };
  let mockSyncUseCase: { execute: ReturnType<typeof vi.fn> };
  let presenter: PublicPlanOptimizingPresenter;
  let uxAnalytics: { trackRecoveryAction: ReturnType<typeof vi.fn> };
  let authUser: { id: number; name: string } | null;
  let authService: {
    user: ReturnType<typeof vi.fn>;
    loadCurrentUser: ReturnType<typeof vi.fn>;
  };

  beforeEach(async () => {
    clearPendingPublicPlanSave();
    authUser = null;
    authService = {
      user: vi.fn(() => authUser),
      loadCurrentUser: vi.fn(() => of(authUser))
    };
    mockSubscribeUseCase = { execute: vi.fn(), unsubscribe: vi.fn() };
    mockPrepareUseCase = {
      execute: vi.fn((planId: number) => {
        if (!planId || planId <= 0) {
          return { ok: false, reason: 'invalid_plan' } as const;
        }
        if (!setPendingPublicPlanSave(planId)) {
          return { ok: false, reason: 'storage_unavailable' } as const;
        }
        return { ok: true } as const;
      })
    };
    mockSyncUseCase = { execute: vi.fn() };
    uxAnalytics = { trackRecoveryAction: vi.fn() };

    TestBed.overrideComponent(PublicPlanOptimizingComponent, {
      set: {
        styleUrls: [],
        providers: [
          PublicPlanOptimizingPresenter,
          {
            provide: SUBSCRIBE_PUBLIC_PLAN_OPTIMIZATION_OUTPUT_PORT,
            useExisting: PublicPlanOptimizingPresenter
          },
          {
            provide: SYNC_PUBLIC_PLAN_AUTO_SAVE_PENDING_OUTPUT_PORT,
            useExisting: PublicPlanOptimizingPresenter
          },
          { provide: SubscribePublicPlanOptimizationUseCase, useValue: mockSubscribeUseCase },
          { provide: PreparePublicPlanAutoSavePendingUseCase, useValue: mockPrepareUseCase },
          { provide: SyncPublicPlanAutoSavePendingUseCase, useValue: mockSyncUseCase },
          {
            provide: ActivatedRoute,
            useValue: {
              snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } }
            }
          },
          {
            provide: PublicPlanStore,
            useValue: {
              state: {
                farm: { id: 1, name: 'Test Farm', region: 'jp' },
                selectedCrops: [{ id: 1 }],
                planId: 1
              }
            }
          },
          { provide: ChangeDetectorRef, useValue: { markForCheck: vi.fn(), detectChanges: vi.fn() } }
        ]
      }
    });

    await TestBed.configureTestingModule({
      imports: [PublicPlanOptimizingComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: UxAnalyticsService, useValue: uxAnalytics },
        { provide: AuthService, useValue: authService }
      ]
    }).compileComponents();

    fixture = TestBed.createComponent(PublicPlanOptimizingComponent);
    component = fixture.componentInstance;
    presenter = fixture.debugElement.injector.get(PublicPlanOptimizingPresenter);
    presenter.setView(component);

    const translate = TestBed.inject(TranslateService);
    translate.setDefaultLang('ja');
    translate.use('ja');
    translate.setTranslation(
      'ja',
      {
        'public_plans.title': '作付け計画を作成',
        'public_plans.breadcrumb_root': '作付け計画を作成',
        'public_plans.optimizing.breadcrumb': '最適化中',
        'public_plans.optimizing.status_badge_failed': '作成失敗',
        'public_plans.optimizing.crops_count': '{{count}}種類の作物',
        'public_plans.optimizing.error.title': '計画作成に失敗しました',
        'public_plans.optimizing.error.reload': '再読み込み',
        'public_plans.optimizing.error.try_again': '作物を変更してもう一度試す',
        'public_plans.optimizing.error.start_over': '最初からやり直す',
        'public_plans.optimizing.error.hints.predicting_weather':
          '気象データの準備に時間がかかっている可能性があります。しばらく待ってから再度お試しください。',
        'public_plans.optimizing.error.hints.default':
          '下のボタンから作物を変更するか、最初からやり直してください。',
        'models.cultivation_plan.phase_failed.timeout': '処理がタイムアウトしました',
        'public_plans.optimizing.error.hints.timeout':
          '処理に時間がかかりすぎました。しばらく待ってから再度お試しください。',
        'public_plans.optimizing.auto_save.lead': '計算が終わったら自動でマイプランに保存できます',
        'public_plans.optimizing.auto_save.cta': 'ログインして完了後に自動保存',
        'public_plans.optimizing.auto_save.status_active':
          'ログイン済み：最適化完了後に自動でマイプランへ保存されます',
        'public_plans.optimizing.auto_save.modal_title': '最適化完了後に自動でマイプランへ保存',
        'public_plans.optimizing.auto_save.modal_description':
          'この画面に戻って結果をそのまま保存します。'
      },
      true
    );
  });

  it('keeps the progress layout without an error panel mid-phase', () => {
    component.control = {
      status: 'optimizing',
      progress: 12,
      phaseMessage: '気象データを予測しています...',
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    expect(
      fixture.nativeElement.querySelector(
        '.page-alert-error.public-plan-optimizing__error[role="alert"]'
      )
    ).toBeNull();
    expect(fixture.nativeElement.querySelector('.fixed-progress-bar')).toBeTruthy();
    expect(fixture.nativeElement.textContent).toContain('気象データを予測しています...');
  });

  it('shows failure category detail and hint when optimization fails', () => {
    const state: PublicPlanOptimizingViewState = {
      status: 'failed',
      progress: 0,
      phaseMessage: '気象データの予測に失敗しました',
      failureHint:
        '気象データの準備に時間がかかっている可能性があります。しばらく待ってから再度お試しください。',
      pendingAutoSaveActive: false
    };
    component.control = state;
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent;
    expect(text).toContain('計画作成に失敗しました');
    expect(text).toContain('気象データの予測に失敗しました');
    expect(text).toContain(
      '気象データの準備に時間がかかっている可能性があります。しばらく待ってから再度お試しください。'
    );
    expect(text).not.toContain('処理に失敗しました');
  });

  it('keeps retry actions when optimization fails', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '最適化に失敗しました',
      failureHint: '下のボタンから作物を変更するか、最初からやり直してください。'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent;
    expect(text).toContain('作物を変更してもう一度試す');
    expect(text).toContain('最初からやり直す');
  });

  it('renders accessible error panel in main content when optimization fails', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '気象データの取得に失敗しました',
      failureHint: '地域や農場の設定を確認し、しばらく時間をおいてから再度お試しください。'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    const alert = fixture.nativeElement.querySelector(
      '.page-alert-error.public-plan-optimizing__error[role="alert"]'
    );
    expect(alert).toBeTruthy();
    expect(fixture.nativeElement.querySelector('.fixed-progress-bar')).toBeFalsy();
  });

  it('uses secondary buttons and a tertiary link for recovery actions', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '気象データの取得に失敗しました',
      failureHint: '地域や農場の設定を確認し、しばらく時間をおいてから再度お試しください。'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelectorAll('.btn-primary').length).toBe(0);

    const actions = fixture.nativeElement.querySelector('.public-plan-optimizing__error-actions');
    const actionButtons = actions?.querySelectorAll('.btn');
    expect(actionButtons?.length).toBe(2);
    expect(actionButtons?.[0].classList.contains('btn-secondary')).toBe(true);
    expect(actionButtons?.[1].classList.contains('btn-secondary')).toBe(true);

    const startOverLink = fixture.nativeElement.querySelector(
      '.public-plan-optimizing__error-secondary a'
    ) as HTMLAnchorElement;
    expect(startOverLink?.textContent).toContain('最初からやり直す');
  });

  it('shows timeout category detail and hint when optimization times out', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '処理がタイムアウトしました',
      failureHint: '処理に時間がかかりすぎました。しばらく待ってから再度お試しください。'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent;
    expect(text).toContain('計画作成に失敗しました');
    expect(text).toContain('処理がタイムアウトしました');
    expect(text).toContain('処理に時間がかかりすぎました。しばらく待ってから再度お試しください。');
    expect(text).not.toContain('worker timeout');
  });

  it('tracks reload recovery action when retry is clicked', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '処理がタイムアウトしました',
      failureCategory: 'timeout'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    fixture.nativeElement.querySelector('.public-plan-optimizing__retry')?.click();

    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'reload',
      failure_category: 'timeout',
      flow: 'public_plans'
    });
  });

  it('tracks try_again and start_over recovery actions from failed state', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '処理がタイムアウトしました',
      failureCategory: 'timeout'
,
      pendingAutoSaveActive: false
    };

    component.onRecoveryAction('try_again');
    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'try_again',
      failure_category: 'timeout',
      flow: 'public_plans'
    });

    component.onRecoveryAction('start_over');
    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'start_over',
      failure_category: 'timeout',
      flow: 'public_plans'
    });
  });

  it('shows fallback hint when failure detail is generic', () => {
    component.control = {
      status: 'failed',
      progress: 0,
      phaseMessage: '処理に失敗しました',
      failureHint: '下のボタンから作物を変更するか、最初からやり直してください。'
,
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent;
    expect(text).toContain('処理に失敗しました');
    expect(text).toContain('下のボタンから作物を変更するか、最初からやり直してください。');
  });

  it('shows auto-save sign-in card for guest while optimizing and opens modal on click', () => {
    authUser = null;
    component.control = {
      status: 'optimizing',
      progress: 30,
      phaseMessage: '最適化中',
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    const card = fixture.nativeElement.querySelector('.public-plan-optimizing__auto-save-card');
    expect(card).toBeTruthy();
    const cta = card.querySelector('button.btn-primary') as HTMLButtonElement;
    expect(cta).toBeTruthy();
    cta.click();

    const host = fixture.debugElement.query(By.directive(SignInContextModalHostComponent))
      .componentInstance as SignInContextModalHostComponent;
    expect(host.open).toBe(true);
    expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":1');
  });

  it('shows active auto-save status when signed in with matching pending plan save', () => {
    authUser = { id: 10, name: 'Farmer' };
    setPendingPublicPlanSave(1);
    component.control = {
      status: 'optimizing',
      progress: 50,
      phaseMessage: '最適化中',
      pendingAutoSaveActive: true
    };
    fixture.detectChanges();

    const status = fixture.nativeElement.querySelector('.public-plan-optimizing__auto-save-status');
    expect(status).toBeTruthy();
    expect(status.textContent).toContain('ログイン済み：最適化完了後に自動でマイプランへ保存されます');
  });

  it('hides auto-save card when signed in without pending save', () => {
    authUser = { id: 10, name: 'Farmer' };
    clearPendingPublicPlanSave();
    component.control = {
      status: 'optimizing',
      progress: 50,
      phaseMessage: '最適化中',
      pendingAutoSaveActive: false
    };
    fixture.detectChanges();

    expect(
      fixture.nativeElement.querySelector('.public-plan-optimizing__auto-save-card')
    ).toBeNull();
  });
});
