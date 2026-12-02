import { Component, Input } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, Router } from '@angular/router';
import { ChangeDetectorRef } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';
import { of, type Observable } from 'rxjs';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { PublicPlanResultsComponent } from './public-plan-results.component';
import { SavePublicPlanUseCase } from '../../usecase/public-plans/save-public-plan.usecase';
import { LoadPublicPlanResultsUseCase } from '../../usecase/public-plans/load-public-plan-results.usecase';
import { PublicPlanResultsPresenter } from '../../usecase/public-plans/public-plan-results.providers';
import { PublicPlanResultsViewState } from './public-plan-results.view';
import { AuthService } from '../../services/auth.service';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { PUBLIC_PLAN_SESSION_PORT } from '../../usecase/public-plans/public-plan-session.port';
import { FlashMessageService } from '../../services/flash-message.service';
import { AppSeoMetaService } from '../../core/seo/app-seo-meta.service';
import { PlanGanttClimateShellComponent } from '../plans/plan-gantt-climate-shell.component';
import { UxAnalyticsService } from '../../services/ux-analytics.service';

@Component({
  selector: 'app-plan-gantt-climate-shell',
  standalone: true,
  template: '<ng-content select="[ganttActionPrefix]" />'
})
class StubPlanGanttClimateShellComponent {
  @Input() data: unknown;
  @Input() planType: 'private' | 'public' | 'demo' = 'public';
}

describe('PublicPlanResultsComponent', () => {
  let component: PublicPlanResultsComponent;
  let saveUseCase: { execute: ReturnType<typeof vi.fn> };
  let loadUseCase: { execute: ReturnType<typeof vi.fn> };
  let mockPresenter: { setView: ReturnType<typeof vi.fn> };
  let authService: { user: ReturnType<typeof vi.fn>; loadCurrentUser: ReturnType<typeof vi.fn> };
  let publicPlanStore: {
    state: { planId: number | null; farm: { name: string } };
    setPlanId: ReturnType<typeof vi.fn>;
    reset: ReturnType<typeof vi.fn>;
    ensureSessionToken: () => string;
  };
  let activatedRoute: { snapshot: { queryParamMap: { get: ReturnType<typeof vi.fn> } } };
  let router: { navigate: ReturnType<typeof vi.fn> };
  let cdr: { markForCheck: ReturnType<typeof vi.fn> };
  let flashMessage: { show: ReturnType<typeof vi.fn> };
  let mockTranslate: {
    instant: ReturnType<typeof vi.fn>;
    onLangChange: Observable<unknown>;
  };
  let uxAnalytics: { trackRecoveryAction: ReturnType<typeof vi.fn> };

  beforeEach(() => {
    saveUseCase = { execute: vi.fn(() => of(undefined)) };
    loadUseCase = { execute: vi.fn(() => of(undefined)) };
    mockPresenter = { setView: vi.fn() };
    authService = { user: vi.fn(), loadCurrentUser: vi.fn(() => of(null)) };
    publicPlanStore = {
      state: { planId: null, farm: { name: 'Test Farm' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };
    activatedRoute = {
      snapshot: {
        queryParamMap: { get: vi.fn() }
      }
    };
    router = { navigate: vi.fn(() => Promise.resolve(true)) };
    cdr = { markForCheck: vi.fn() };
    flashMessage = { show: vi.fn() };
    mockTranslate = {
      instant: vi.fn((key: string) => {
        if (key === 'public_plans.errors.restart') {
          return 'Please start over.';
        }
        if (key === 'public_plans.errors.storage_unavailable') {
          return 'Browser storage is unavailable.';
        }
        return key;
      }),
      onLangChange: of({ lang: 'ja', translations: {} })
    };
    uxAnalytics = { trackRecoveryAction: vi.fn() };

    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        PublicPlanResultsComponent,
        { provide: ActivatedRoute, useValue: activatedRoute },
        { provide: Router, useValue: router },
        { provide: AuthService, useValue: authService },
        { provide: PublicPlanStore, useValue: publicPlanStore },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanStore },
        { provide: FlashMessageService, useValue: flashMessage },
        { provide: LoadPublicPlanResultsUseCase, useValue: loadUseCase },
        { provide: SavePublicPlanUseCase, useValue: saveUseCase },
        { provide: PublicPlanResultsPresenter, useValue: mockPresenter },
        { provide: ChangeDetectorRef, useValue: cdr },
        { provide: TranslateService, useValue: mockTranslate },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        { provide: UxAnalyticsService, useValue: uxAnalytics }
      ]
    });

    component = TestBed.inject(PublicPlanResultsComponent);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    sessionStorage.clear();
  });

  it('implements View control getter/setter', () => {
    const state: PublicPlanResultsViewState = {
      loading: false,
      error: null, data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    component.control = state;
    expect(component.control).toEqual(state);
    expect(cdr.markForCheck).toHaveBeenCalled();
  });

  describe('savePlan', () => {
    beforeEach(() => {
      Object.defineProperty(window, 'location', {
        value: { href: 'http://localhost:4200/public-plans/results?planId=123' },
        writable: true,
        configurable: true
      });
    });

    it('navigates to /login when user is not authenticated', () => {
      authService.user.mockReturnValue(null);
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('123');
      component.savePlan();

      expect(router.navigate).toHaveBeenCalledWith(['/login'], {
        queryParams: { return_to: 'http://localhost:4200/public-plans/results?planId=123' }
      });
      expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":123');
      expect(saveUseCase.execute).not.toHaveBeenCalled();
    });

    it('calls saveUseCase.execute with planId from query params when user is authenticated', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('123');

      component.savePlan();

      expect(saveUseCase.execute).toHaveBeenCalledWith({ planId: 123 });
    });

    it('calls saveUseCase.execute with planId from store when query param is not available', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue(null);
      publicPlanStore.state.planId = 456;

      component.savePlan();

      expect(saveUseCase.execute).toHaveBeenCalledWith({ planId: 456 });
    });

    it('shows flash when pending save cannot be stored', () => {
      authService.user.mockReturnValue(null);
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('123');
      const originalLocalStorage = globalThis.localStorage;
      Object.defineProperty(globalThis, 'localStorage', {
        configurable: true,
        value: undefined
      });

      component.savePlan();

      expect(router.navigate).not.toHaveBeenCalled();
      expect(mockTranslate.instant).toHaveBeenCalledWith('public_plans.errors.storage_unavailable');
      expect(flashMessage.show).toHaveBeenCalledWith({
        type: 'error',
        text: 'Browser storage is unavailable.'
      });

      Object.defineProperty(globalThis, 'localStorage', {
        configurable: true,
        value: originalLocalStorage
      });
    });

    it('shows flash when planId is not available', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue(null);
      publicPlanStore.state.planId = null;

      component.savePlan();

      expect(saveUseCase.execute).not.toHaveBeenCalled();
      expect(mockTranslate.instant).toHaveBeenCalledWith('public_plans.errors.restart');
      expect(flashMessage.show).toHaveBeenCalledWith({
        type: 'error',
        text: 'Please start over.'
      });
    });
  });

  describe('pending save after login', () => {
    it('runs save once when pending exists after loadCurrentUser without clearing pending storage', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      authService.loadCurrentUser.mockReturnValue(of({ id: 1, name: 'Test User' }));
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('123');
      localStorage.setItem(
        'agrr_pending_public_plan_save',
        JSON.stringify({ planId: 123, at: new Date().toISOString() })
      );

      component.ngOnInit();

      expect(saveUseCase.execute).toHaveBeenCalledTimes(1);
      expect(saveUseCase.execute).toHaveBeenCalledWith({ planId: 123 });
      expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":123');
    });

    it('does not run pending save twice on repeated ngOnInit', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      authService.loadCurrentUser.mockReturnValue(of({ id: 1, name: 'Test User' }));
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('123');
      localStorage.setItem(
        'agrr_pending_public_plan_save',
        JSON.stringify({ planId: 123, at: new Date().toISOString() })
      );

      component.ngOnInit();
      component.ngOnInit();

      expect(saveUseCase.execute).toHaveBeenCalledTimes(1);
    });

    it('saves pending plan id when fallback plan id differs after login', () => {
      authService.user.mockReturnValue({ id: 1, name: 'Test User' });
      authService.loadCurrentUser.mockReturnValue(of({ id: 1, name: 'Test User' }));
      activatedRoute.snapshot.queryParamMap.get.mockReturnValue('456');
      publicPlanStore.state.planId = 456;
      localStorage.setItem(
        'agrr_pending_public_plan_save',
        JSON.stringify({ planId: 123, at: new Date().toISOString() })
      );

      component.ngOnInit();

      expect(saveUseCase.execute).toHaveBeenCalledWith({ planId: 123 });
    });
  });

  it('uses i18n restart key when planId is missing on init', () => {
    activatedRoute.snapshot.queryParamMap.get.mockReturnValue(null);
    publicPlanStore.state.planId = null;

    component.ngOnInit();

    expect(component.control.error).toBe('public_plans.errors.restart');
    expect(component.control.loading).toBe(false);
  });

  it('reloads results when retry is requested after load failure', () => {
    activatedRoute.snapshot.queryParamMap.get.mockReturnValue('42');
    component.control = {
      loading: false,
      error: 'common.api_error.not_found',
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };

    component.reload();

    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'reload',
      failure_category: 'not_found',
      flow: 'public_plans'
    });
    expect(loadUseCase.execute).toHaveBeenCalledWith({ planId: 42 });
    expect(component.control.loading).toBe(true);
    expect(component.control.error).toBeNull();
    expect(component.control.data).toBeNull();
  });

  it('tracks try_again and start_over recovery actions from failed state', () => {
    component.control = {
      loading: false,
      error: 'common.api_error.not_found',
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };

    component.onRecoveryAction('try_again');
    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'try_again',
      failure_category: 'not_found',
      flow: 'public_plans'
    });

    component.onRecoveryAction('start_over');
    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'start_over',
      failure_category: 'not_found',
      flow: 'public_plans'
    });
  });

  it('tracks backend_warmup failure_category when results fail during warmup', () => {
    component.control = {
      loading: false,
      error: 'common.backend_warmup.database',
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };

    component.onRecoveryAction('reload');

    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'reload',
      failure_category: 'backend_warmup',
      flow: 'public_plans'
    });
  });

  it('does not track recovery action when results are not in error state', () => {
    component.control = {
      loading: false,
      error: null,
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };

    component.onRecoveryAction('reload');

    expect(uxAnalytics.trackRecoveryAction).not.toHaveBeenCalled();
  });

  it('does not reload when planId is unavailable', () => {
    activatedRoute.snapshot.queryParamMap.get.mockReturnValue(null);
    publicPlanStore.state.planId = null;
    component.control = {
      loading: false,
      error: 'common.api_error.not_found',
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };

    component.reload();

    expect(loadUseCase.execute).not.toHaveBeenCalled();
    expect(component.control.error).toBe('common.api_error.not_found');
  });
});

describe('PublicPlanResultsComponent (template)', () => {
  it('shows recovery actions when results load fails', async () => {
    const { TestBed } = await import('@angular/core/testing');
    const { provideRouter } = await import('@angular/router');
    const { TranslateModule, TranslateService } = await import('@ngx-translate/core');
    const { PublicPlanResultsComponent } = await import('./public-plan-results.component');
    const { LoadPublicPlanResultsUseCase } = await import(
      '../../usecase/public-plans/load-public-plan-results.usecase'
    );
    const { SavePublicPlanUseCase } = await import('../../usecase/public-plans/save-public-plan.usecase');
    const { PublicPlanResultsPresenter } = await import(
      '../../usecase/public-plans/public-plan-results.providers'
    );
    const { PublicPlanStore } = await import('../../services/public-plans/public-plan-store.service');
    const { FlashMessageService } = await import('../../services/flash-message.service');
    const { AuthService } = await import('../../services/auth.service');
    const { AppSeoMetaService } = await import('../../core/seo/app-seo-meta.service');
    const { UxAnalyticsService } = await import('../../services/ux-analytics.service');
    const { ActivatedRoute } = await import('@angular/router');
    const { of } = await import('rxjs');
    const { vi } = await import('vitest');

    const publicPlanSessionMock = {
      state: { planId: 1, farm: { name: 'Test Farm', region: 'jp' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };
    const uxAnalytics = { trackRecoveryAction: vi.fn() };

    await TestBed.configureTestingModule({
      imports: [PublicPlanResultsComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: LoadPublicPlanResultsUseCase, useValue: { execute: vi.fn() } },
        { provide: SavePublicPlanUseCase, useValue: { execute: vi.fn() } },
        { provide: PublicPlanResultsPresenter, useValue: { setView: vi.fn() } },
        {
          provide: PublicPlanStore,
          useValue: publicPlanSessionMock
        },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanSessionMock },
        { provide: FlashMessageService, useValue: { show: vi.fn() } },
        {
          provide: AuthService,
          useValue: { user: vi.fn(), loadCurrentUser: vi.fn(() => of(null)) }
        },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        { provide: UxAnalyticsService, useValue: uxAnalytics },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } } }
        }
      ]
    }).compileComponents();

    const fixture = TestBed.createComponent(PublicPlanResultsComponent);
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('ja', {
      'public_plans.title': '作付け計画を作成',
      'public_plans.breadcrumb_root': '作付け計画を作成',
      'public_plans.results.breadcrumb': '結果',
      'public_plans.results.error.title': '結果の読み込みに失敗しました',
      'public_plans.optimizing.error.reload': '再読み込み',
      'public_plans.optimizing.error.try_again': '作物を変更してもう一度試す',
      'public_plans.optimizing.error.start_over': '最初からやり直す',
      'common.api_error.not_found': 'リソースが見つかりません'
    });
    translate.setDefaultLang('ja');
    translate.use('ja');

    fixture.componentInstance.control = {
      loading: false,
      error: 'common.api_error.not_found',
      data: null,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    fixture.detectChanges();

    const alert = fixture.nativeElement.querySelector(
      '.page-alert-error.public-plan-optimizing__error[role="alert"]'
    );
    expect(alert).toBeTruthy();

    const text = fixture.nativeElement.textContent;
    expect(text).toContain('結果の読み込みに失敗しました');
    expect(text).toContain('リソースが見つかりません');
    expect(text).toContain('再読み込み');
    expect(text).toContain('作物を変更してもう一度試す');
    expect(text).toContain('最初からやり直す');
    expect(text).not.toContain('404');
    expect(text).not.toContain('Http failure');

    const actions = fixture.nativeElement.querySelector('.public-plan-optimizing__error-actions');
    const actionButtons = actions?.querySelectorAll('.btn');
    expect(actionButtons?.length).toBe(2);
    expect(actionButtons?.[0].classList.contains('btn-secondary')).toBe(true);
    expect(actionButtons?.[1].classList.contains('btn-secondary')).toBe(true);

    const selectCropLink = actionButtons?.[1] as HTMLAnchorElement;
    expect(selectCropLink.getAttribute('href')).toContain('/public-plans/select-crop');

    const startOverLink = fixture.nativeElement.querySelector(
      '.public-plan-optimizing__error-secondary a'
    ) as HTMLAnchorElement;
    expect(startOverLink?.getAttribute('href')).toContain('/public-plans/new');

    fixture.nativeElement.querySelector('.public-plan-optimizing__retry')?.click();
    expect(uxAnalytics.trackRecoveryAction).toHaveBeenCalledWith({
      recovery_action: 'reload',
      failure_category: 'not_found',
      flow: 'public_plans'
    });
  });

  it('shows guest gantt save CTA that triggers savePlan on click', async () => {
    const { TestBed } = await import('@angular/core/testing');
    const { provideRouter, Router } = await import('@angular/router');
    const { TranslateModule, TranslateService } = await import('@ngx-translate/core');
    const { PublicPlanResultsComponent } = await import('./public-plan-results.component');
    const { LoadPublicPlanResultsUseCase } = await import(
      '../../usecase/public-plans/load-public-plan-results.usecase'
    );
    const { SavePublicPlanUseCase } = await import('../../usecase/public-plans/save-public-plan.usecase');
    const { PublicPlanResultsPresenter } = await import(
      '../../usecase/public-plans/public-plan-results.providers'
    );
    const { PublicPlanStore } = await import('../../services/public-plans/public-plan-store.service');
    const { FlashMessageService } = await import('../../services/flash-message.service');
    const { AuthService } = await import('../../services/auth.service');
    const { AppSeoMetaService } = await import('../../core/seo/app-seo-meta.service');
    const { ActivatedRoute } = await import('@angular/router');
    const { of } = await import('rxjs');
    const { vi } = await import('vitest');

    Object.defineProperty(window, 'location', {
      value: { href: 'http://localhost:4200/public-plans/results?planId=1' },
      writable: true,
      configurable: true
    });

    const publicPlanSessionMock = {
      state: { planId: 1, farm: { name: 'Test Farm', region: 'jp' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };

    await TestBed.configureTestingModule({
      imports: [PublicPlanResultsComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: LoadPublicPlanResultsUseCase, useValue: { execute: vi.fn() } },
        { provide: SavePublicPlanUseCase, useValue: { execute: vi.fn() } },
        { provide: PublicPlanResultsPresenter, useValue: { setView: vi.fn() } },
        { provide: PublicPlanStore, useValue: publicPlanSessionMock },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanSessionMock },
        { provide: FlashMessageService, useValue: { show: vi.fn() } },
        {
          provide: AuthService,
          useValue: { user: vi.fn(() => null), loadCurrentUser: vi.fn(() => of(null)) }
        },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } } }
        }
      ]
    })
      .overrideComponent(PublicPlanResultsComponent, {
        remove: { imports: [PlanGanttClimateShellComponent] },
        add: { imports: [StubPlanGanttClimateShellComponent] }
      })
      .compileComponents();

    const fixture = TestBed.createComponent(PublicPlanResultsComponent);
    const router = TestBed.inject(Router);
    const navigateSpy = vi.spyOn(router, 'navigate');
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('ja', {
      'public_plans.title': '作付け計画を作成',
      'public_plans.breadcrumb_root': '作付け計画を作成',
      'public_plans.results.breadcrumb': '結果',
      'public_plans.results.gantt_save.cta': 'この計画を無料で保存',
      'public_plans.results.gantt_save.hint': 'ログイン後、自動でマイプランに保存されます',
      'public_plans.results.private_value_preview.toggle_summary': 'ログイン後に使える機能（3）',
      'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
      'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
      'public_plans.results.private_value_preview.weather_reschedule.description': '天候提案',
      'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
      'public_plans.results.private_value_preview.learn_loop.description': '学習',
      'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
      'public_plans.results.private_value_preview.work_gdd_comparison.description': 'GDD比較',
      'public_plans.results.next_steps.title': '次のステップ',
      'public_plans.results.next_steps.lead': '保存後はこの順で進めましょう。',
      'public_plans.results.next_steps.step_label.1': 'ステップ 1',
      'public_plans.results.next_steps.step_label.2': 'ステップ 2',
      'public_plans.results.next_steps.step_label.3': 'ステップ 3',
      'public_plans.results.next_steps.save.title': 'マイプランに保存',
      'public_plans.results.next_steps.save.description': '取り込み',
      'public_plans.results.next_steps.task_schedule.title': '作業予定を確認',
      'public_plans.results.next_steps.task_schedule.description': '確認',
      'public_plans.results.next_steps.work_record.title': '作業を記録',
      'public_plans.results.next_steps.work_record.description': '記録',
      'public_plans.results.next_steps.cta.login_save': 'ログインして保存',
      'public_plans.results.next_steps.locked_hint': '保存後に利用できます'
    });
    translate.setDefaultLang('ja');
    translate.use('ja');

    fixture.componentInstance.control = {
      loading: false,
      error: null,
      data: { success: true, data: { id: 1, fields: [], crops: [], cultivations: [] } } as never,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    fixture.detectChanges();

    const saveCta = fixture.nativeElement.querySelector(
      '.public-plan-results__gantt-save-cta'
    ) as HTMLButtonElement;
    expect(saveCta).not.toBeNull();
    expect(saveCta.textContent).toContain('この計画を無料で保存');

    saveCta.click();

    expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":1');
    expect(navigateSpy).toHaveBeenCalledWith(['/login'], {
      queryParams: { return_to: 'http://localhost:4200/public-plans/results?planId=1' }
    });
  });

  it('places gantt before private preview and next steps for guests', async () => {
    const { TestBed } = await import('@angular/core/testing');
    const { provideRouter } = await import('@angular/router');
    const { TranslateModule, TranslateService } = await import('@ngx-translate/core');
    const { PublicPlanResultsComponent } = await import('./public-plan-results.component');
    const { LoadPublicPlanResultsUseCase } = await import(
      '../../usecase/public-plans/load-public-plan-results.usecase'
    );
    const { SavePublicPlanUseCase } = await import('../../usecase/public-plans/save-public-plan.usecase');
    const { PublicPlanResultsPresenter } = await import(
      '../../usecase/public-plans/public-plan-results.providers'
    );
    const { PublicPlanStore } = await import('../../services/public-plans/public-plan-store.service');
    const { FlashMessageService } = await import('../../services/flash-message.service');
    const { AuthService } = await import('../../services/auth.service');
    const { AppSeoMetaService } = await import('../../core/seo/app-seo-meta.service');
    const { ActivatedRoute } = await import('@angular/router');
    const { of } = await import('rxjs');
    const { vi } = await import('vitest');

    const publicPlanSessionMock = {
      state: { planId: 1, farm: { name: 'Test Farm', region: 'jp' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };

    await TestBed.configureTestingModule({
      imports: [PublicPlanResultsComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: LoadPublicPlanResultsUseCase, useValue: { execute: vi.fn() } },
        { provide: SavePublicPlanUseCase, useValue: { execute: vi.fn() } },
        { provide: PublicPlanResultsPresenter, useValue: { setView: vi.fn() } },
        {
          provide: PublicPlanStore,
          useValue: publicPlanSessionMock
        },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanSessionMock },
        { provide: FlashMessageService, useValue: { show: vi.fn() } },
        {
          provide: AuthService,
          useValue: { user: vi.fn(() => null), loadCurrentUser: vi.fn(() => of(null)) }
        },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } } }
        }
      ]
    })
      .overrideComponent(PublicPlanResultsComponent, {
        remove: { imports: [PlanGanttClimateShellComponent] },
        add: { imports: [StubPlanGanttClimateShellComponent] }
      })
      .compileComponents();

    const fixture = TestBed.createComponent(PublicPlanResultsComponent);
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('ja', {
      'public_plans.title': '作付け計画を作成',
      'public_plans.breadcrumb_root': '作付け計画を作成',
      'public_plans.results.breadcrumb': '結果',
      'public_plans.results.private_value_preview.toggle_summary': 'ログイン後に使える機能（3）',
      'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
      'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
      'public_plans.results.private_value_preview.weather_reschedule.description': '天候提案',
      'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
      'public_plans.results.private_value_preview.learn_loop.description': '学習',
      'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
      'public_plans.results.private_value_preview.work_gdd_comparison.description': 'GDD比較',
      'public_plans.results.next_steps.title': '次のステップ',
      'public_plans.results.next_steps.lead': '保存後はこの順で進めましょう。',
      'public_plans.results.next_steps.step_label.1': 'ステップ 1',
      'public_plans.results.next_steps.step_label.2': 'ステップ 2',
      'public_plans.results.next_steps.step_label.3': 'ステップ 3',
      'public_plans.results.next_steps.save.title': 'マイプランに保存',
      'public_plans.results.next_steps.save.description': '取り込み',
      'public_plans.results.next_steps.task_schedule.title': '作業予定を確認',
      'public_plans.results.next_steps.task_schedule.description': '確認',
      'public_plans.results.next_steps.work_record.title': '作業を記録',
      'public_plans.results.next_steps.work_record.description': '記録',
      'public_plans.results.next_steps.cta.login_save': 'ログインして保存',
      'public_plans.results.next_steps.cta.save': 'マイプランに保存',
      'public_plans.results.next_steps.locked_hint': '保存後に利用できます',
      'public_plans.results.view_my_plans': 'マイプラン一覧',
      'public_plans.results.gantt_save.cta': 'この計画を無料で保存',
      'public_plans.results.gantt_save.hint': 'ログイン後、自動でマイプランに保存されます'
    });
    translate.setDefaultLang('ja');
    translate.use('ja');

    fixture.componentInstance.control = {
      loading: false,
      error: null, data: {
        success: true,
        data: {
          id: 1,
          plan_year: 2026,
          plan_name: 'Test',
          status: 'active',
          total_area: 100,
          planning_start_date: '2026-01-01',
          planning_end_date: '2026-12-31',
          fields: [{ id: 1, field_id: 1, name: 'F1', area: 100, daily_fixed_cost: 0 }],
          crops: [],
          cultivations: [
            {
              id: 1,
              field_id: 1,
              field_name: 'F1',
              crop_id: 1,
              crop_name: 'C',
              area: 100,
              start_date: '2026-01-01',
              completion_date: '2026-06-01',
              cultivation_days: 150,
              estimated_cost: 0,
              revenue: 0,
              profit: 0,
              status: 'active'
            }
          ]
        },
        total_profit: 0,
        total_revenue: 0,
        total_cost: 0
      } as never,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    fixture.detectChanges();

    const gantt = fixture.nativeElement.querySelector('app-plan-gantt-climate-shell');
    const nextSteps = fixture.nativeElement.querySelector('app-public-plan-results-next-steps');
    const preview = fixture.nativeElement.querySelector('app-public-plan-private-value-preview');
    expect(gantt).not.toBeNull();
    expect(nextSteps).not.toBeNull();
    expect(preview).not.toBeNull();
    expect(gantt.compareDocumentPosition(preview) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(preview.compareDocumentPosition(nextSteps) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    expect(fixture.nativeElement.querySelector('.public-plan-results__gantt-prefix')).not.toBeNull();
    expect(fixture.nativeElement.querySelector('.public-plan-results__gantt-save-cta')).not.toBeNull();
    expect(fixture.nativeElement.querySelector('.btn-white')).toBeNull();
    expect(fixture.nativeElement.textContent).toContain('次のステップ');
    expect(fixture.nativeElement.querySelector('details.public-plan-private-value-preview')).not.toBeNull();
  });

  it('shows view my plans in gantt prefix and next-steps before preview when logged in', async () => {
    const { TestBed } = await import('@angular/core/testing');
    const { provideRouter } = await import('@angular/router');
    const { TranslateModule, TranslateService } = await import('@ngx-translate/core');
    const { PublicPlanResultsComponent } = await import('./public-plan-results.component');
    const { LoadPublicPlanResultsUseCase } = await import(
      '../../usecase/public-plans/load-public-plan-results.usecase'
    );
    const { SavePublicPlanUseCase } = await import('../../usecase/public-plans/save-public-plan.usecase');
    const { PublicPlanResultsPresenter } = await import(
      '../../usecase/public-plans/public-plan-results.providers'
    );
    const { PublicPlanStore } = await import('../../services/public-plans/public-plan-store.service');
    const { FlashMessageService } = await import('../../services/flash-message.service');
    const { AuthService } = await import('../../services/auth.service');
    const { AppSeoMetaService } = await import('../../core/seo/app-seo-meta.service');
    const { ActivatedRoute } = await import('@angular/router');
    const { of } = await import('rxjs');
    const { vi } = await import('vitest');

    const publicPlanSessionMock = {
      state: { planId: 1, farm: { name: 'Test Farm', region: 'jp' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };

    await TestBed.configureTestingModule({
      imports: [PublicPlanResultsComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: LoadPublicPlanResultsUseCase, useValue: { execute: vi.fn() } },
        { provide: SavePublicPlanUseCase, useValue: { execute: vi.fn() } },
        { provide: PublicPlanResultsPresenter, useValue: { setView: vi.fn() } },
        {
          provide: PublicPlanStore,
          useValue: publicPlanSessionMock
        },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanSessionMock },
        { provide: FlashMessageService, useValue: { show: vi.fn() } },
        {
          provide: AuthService,
          useValue: {
            user: vi.fn(() => ({ id: 1, email: 'farmer@example.com' })),
            loadCurrentUser: vi.fn(() => of({ id: 1, email: 'farmer@example.com' }))
          }
        },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } } }
        }
      ]
    })
      .overrideComponent(PublicPlanResultsComponent, {
        remove: { imports: [PlanGanttClimateShellComponent] },
        add: { imports: [StubPlanGanttClimateShellComponent] }
      })
      .compileComponents();

    const fixture = TestBed.createComponent(PublicPlanResultsComponent);
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('ja', {
      'public_plans.title': '作付け計画を作成',
      'public_plans.breadcrumb_root': '作付け計画を作成',
      'public_plans.results.breadcrumb': '結果',
      'public_plans.results.view_my_plans': 'マイプラン一覧',
      'public_plans.results.private_value_preview.toggle_summary_logged_in': '保存後に使える機能（3）',
      'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
      'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
      'public_plans.results.private_value_preview.weather_reschedule.description': '天候提案',
      'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
      'public_plans.results.private_value_preview.learn_loop.description': '学習',
      'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
      'public_plans.results.private_value_preview.work_gdd_comparison.description': 'GDD比較',
      'public_plans.results.next_steps.title': '次のステップ',
      'public_plans.results.next_steps.lead': '保存後はこの順で進めましょう。',
      'public_plans.results.next_steps.step_label.1': 'ステップ 1',
      'public_plans.results.next_steps.step_label.2': 'ステップ 2',
      'public_plans.results.next_steps.step_label.3': 'ステップ 3',
      'public_plans.results.next_steps.save.title': 'マイプランに保存',
      'public_plans.results.next_steps.save.description': '取り込み',
      'public_plans.results.next_steps.task_schedule.title': '作業予定を確認',
      'public_plans.results.next_steps.task_schedule.description': '確認',
      'public_plans.results.next_steps.work_record.title': '作業を記録',
      'public_plans.results.next_steps.work_record.description': '記録',
      'public_plans.results.next_steps.cta.save': 'マイプランに保存',
      'public_plans.results.next_steps.locked_hint': '保存後に利用できます'
    });
    translate.setDefaultLang('ja');
    translate.use('ja');

    fixture.componentInstance.control = {
      loading: false,
      error: null,
      data: { success: true, data: { id: 1, fields: [], crops: [], cultivations: [] } } as never,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    fixture.detectChanges();

    const nextSteps = fixture.nativeElement.querySelector('app-public-plan-results-next-steps');
    const preview = fixture.nativeElement.querySelector('app-public-plan-private-value-preview');
    expect(nextSteps.compareDocumentPosition(preview) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(fixture.nativeElement.querySelector('.public-plan-results__gantt-save-cta')).toBeNull();
    const myPlansLink = fixture.nativeElement.querySelector(
      '.public-plan-results__gantt-prefix a.btn-white'
    ) as HTMLAnchorElement;
    expect(myPlansLink).not.toBeNull();
    expect(myPlansLink.getAttribute('href')).toContain('/plans');
    expect(myPlansLink.textContent).toContain('マイプラン一覧');
  });

  it('shows save-after private preview summary when logged in', async () => {
    const { TestBed } = await import('@angular/core/testing');
    const { provideRouter } = await import('@angular/router');
    const { TranslateModule, TranslateService } = await import('@ngx-translate/core');
    const { PublicPlanResultsComponent } = await import('./public-plan-results.component');
    const { LoadPublicPlanResultsUseCase } = await import(
      '../../usecase/public-plans/load-public-plan-results.usecase'
    );
    const { SavePublicPlanUseCase } = await import('../../usecase/public-plans/save-public-plan.usecase');
    const { PublicPlanResultsPresenter } = await import(
      '../../usecase/public-plans/public-plan-results.providers'
    );
    const { PublicPlanStore } = await import('../../services/public-plans/public-plan-store.service');
    const { FlashMessageService } = await import('../../services/flash-message.service');
    const { AuthService } = await import('../../services/auth.service');
    const { AppSeoMetaService } = await import('../../core/seo/app-seo-meta.service');
    const { ActivatedRoute } = await import('@angular/router');
    const { of } = await import('rxjs');
    const { vi } = await import('vitest');

    const publicPlanSessionMock = {
      state: { planId: 1, farm: { name: 'Test Farm', region: 'jp' } },
      setPlanId: vi.fn(),
      reset: vi.fn(),
      ensureSessionToken: () => 'test-session-token'
    };

    await TestBed.configureTestingModule({
      imports: [PublicPlanResultsComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: LoadPublicPlanResultsUseCase, useValue: { execute: vi.fn() } },
        { provide: SavePublicPlanUseCase, useValue: { execute: vi.fn() } },
        { provide: PublicPlanResultsPresenter, useValue: { setView: vi.fn() } },
        {
          provide: PublicPlanStore,
          useValue: publicPlanSessionMock
        },
        { provide: PUBLIC_PLAN_SESSION_PORT, useValue: publicPlanSessionMock },
        { provide: FlashMessageService, useValue: { show: vi.fn() } },
        {
          provide: AuthService,
          useValue: {
            user: vi.fn(() => ({ id: 1, email: 'farmer@example.com' })),
            loadCurrentUser: vi.fn(() => of({ id: 1, email: 'farmer@example.com' }))
          }
        },
        {
          provide: AppSeoMetaService,
          useValue: { refreshPublicPlanResultsMeta: vi.fn() }
        },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap: { get: vi.fn().mockReturnValue('1') } } }
        }
      ]
    })
      .overrideComponent(PublicPlanResultsComponent, {
        remove: { imports: [PlanGanttClimateShellComponent] },
        add: { imports: [StubPlanGanttClimateShellComponent] }
      })
      .compileComponents();

    const fixture = TestBed.createComponent(PublicPlanResultsComponent);
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('ja', {
      'public_plans.title': '作付け計画を作成',
      'public_plans.breadcrumb_root': '作付け計画を作成',
      'public_plans.results.breadcrumb': '結果',
      'public_plans.results.private_value_preview.toggle_summary': 'ログイン後に使える機能（3）',
      'public_plans.results.private_value_preview.toggle_summary_logged_in': '保存後に使える機能（3）',
      'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
      'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
      'public_plans.results.private_value_preview.weather_reschedule.description': '天候提案',
      'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
      'public_plans.results.private_value_preview.learn_loop.description': '学習',
      'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
      'public_plans.results.private_value_preview.work_gdd_comparison.description': 'GDD比較',
      'public_plans.results.next_steps.title': '次のステップ',
      'public_plans.results.next_steps.lead': '保存後はこの順で進めましょう。',
      'public_plans.results.next_steps.step_label.1': 'ステップ 1',
      'public_plans.results.next_steps.step_label.2': 'ステップ 2',
      'public_plans.results.next_steps.step_label.3': 'ステップ 3',
      'public_plans.results.next_steps.save.title': 'マイプランに保存',
      'public_plans.results.next_steps.save.description': '取り込み',
      'public_plans.results.next_steps.task_schedule.title': '作業予定を確認',
      'public_plans.results.next_steps.task_schedule.description': '確認',
      'public_plans.results.next_steps.work_record.title': '作業を記録',
      'public_plans.results.next_steps.work_record.description': '記録',
      'public_plans.results.next_steps.cta.login_save': 'ログインして保存',
      'public_plans.results.next_steps.cta.save': 'マイプランに保存',
      'public_plans.results.next_steps.locked_hint': '保存後に利用できます',
      'public_plans.results.view_my_plans': 'マイプラン一覧'
    });
    translate.setDefaultLang('ja');
    translate.use('ja');

    fixture.componentInstance.control = {
      loading: false,
      error: null,
      data: {
        success: true,
        data: {
          id: 1,
          plan_year: 2026,
          plan_name: 'Test',
          status: 'active',
          total_area: 100,
          planning_start_date: '2026-01-01',
          planning_end_date: '2026-12-31',
          fields: [{ id: 1, field_id: 1, name: 'F1', area: 100, daily_fixed_cost: 0 }],
          crops: [],
          cultivations: [
            {
              id: 1,
              field_id: 1,
              field_name: 'F1',
              crop_id: 1,
              crop_name: 'C',
              area: 100,
              start_date: '2026-01-01',
              completion_date: '2026-06-01',
              cultivation_days: 150,
              estimated_cost: 0,
              revenue: 0,
              profit: 0,
              status: 'active'
            }
          ]
        },
        total_profit: 0,
        total_revenue: 0,
        total_cost: 0
      } as never,
      savedPrivatePlanId: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null
    };
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent ?? '';
    expect(text).toContain('保存後に使える機能（3）');
    expect(text).not.toContain('ログイン後に使える機能（3）');
  });
});
