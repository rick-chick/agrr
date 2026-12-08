import { ComponentFixture, TestBed } from '@angular/core/testing';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { provideRouter, Router } from '@angular/router';
import { vi } from 'vitest';
import { PlanListComponent } from './plan-list.component';
import { LoadPlanListUseCase } from '../../usecase/plans/load-plan-list.usecase';
import { DeletePlanUseCase } from '../../usecase/plans/delete-plan.usecase';
import { PlanListPresenter } from '../../usecase/plans/plan-list.providers';
import { LOAD_PLAN_LIST_OUTPUT_PORT } from '../../usecase/plans/load-plan-list.output-port';
import { DELETE_PLAN_OUTPUT_PORT } from '../../usecase/plans/delete-plan.output-port';
import { PLAN_GATEWAY } from '../../usecase/plans/plan-gateway';
import { PlanListViewState } from './plan-list.view';
import { PlanListPlan } from '../../domain/plans/plan-list-plan';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { SavePublicPlanUseCase } from '../../usecase/public-plans/save-public-plan.usecase';
import { SAVE_PUBLIC_PLAN_OUTPUT_PORT } from '../../usecase/public-plans/save-public-plan.output-port';
import { BACKEND_WARMUP_I18N } from '../../core/backend-warmup/backend-warmup';
import { clearPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';

describe('PlanListComponent', () => {
  let component: PlanListComponent;
  let fixture: ComponentFixture<PlanListComponent>;
  let loadUseCase: { execute: ReturnType<typeof vi.fn> };
  let deleteUseCase: { execute: ReturnType<typeof vi.fn> };
  let savePublicPlanUseCase: { execute: ReturnType<typeof vi.fn> };
  let presenter: { setView: ReturnType<typeof vi.fn> };
  let cdr: { markForCheck: ReturnType<typeof vi.fn> };
  let publicPlanStore: { state: { planId: number | null }; reset: ReturnType<typeof vi.fn> };

  const renderPlans = async (plans: PlanListPlan[]) => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans,
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
        resolvedHandoffPlanId:
          publicPlanStore.state.planId != null && publicPlanStore.state.planId > 0
            ? publicPlanStore.state.planId
            : null
      };
      fixture.detectChanges();
      await fixture.whenStable();
      return fixture.nativeElement;
    } finally {
      loadSpy.mockRestore();
    }
  };

  beforeEach(async () => {
    HTMLDialogElement.prototype.showModal = vi.fn();
    HTMLDialogElement.prototype.close = vi.fn();

    loadUseCase = { execute: vi.fn() };
    deleteUseCase = { execute: vi.fn() };
    savePublicPlanUseCase = { execute: vi.fn() };
    presenter = { setView: vi.fn() };
    cdr = { markForCheck: vi.fn() };
    publicPlanStore = { state: { planId: null }, reset: vi.fn() };
    clearPendingPublicPlanSave();

    await TestBed.configureTestingModule({
      imports: [PlanListComponent, TranslateModule.forRoot()],
      providers: [provideRouter([])]
    })
      .overrideComponent(PlanListComponent, {
        set: {
          providers: [
            { provide: LoadPlanListUseCase, useValue: loadUseCase },
            { provide: DeletePlanUseCase, useValue: deleteUseCase },
            { provide: SavePublicPlanUseCase, useValue: savePublicPlanUseCase },
            { provide: PlanListPresenter, useValue: presenter },
            { provide: LOAD_PLAN_LIST_OUTPUT_PORT, useValue: presenter },
            { provide: DELETE_PLAN_OUTPUT_PORT, useValue: presenter },
            { provide: SAVE_PUBLIC_PLAN_OUTPUT_PORT, useValue: presenter },
            { provide: PLAN_GATEWAY, useValue: {} },
            { provide: PublicPlanStore, useValue: publicPlanStore }
          ]
        }
      })
      .compileComponents();

    fixture = TestBed.createComponent(PlanListComponent);
    component = fixture.componentInstance;

    const translateService = TestBed.inject(TranslateService);
    translateService.setTranslation('en', {
      plans: {
        index: {
          delete_confirm_message:
            'Delete this cultivation plan? Field assignments and work record links will be removed. You can undo shortly after deleting.',
          input_gap: {
            unrecorded_summary: 'Unrecorded: {{count}}',
            action_required_summary: 'Action required: {{count}}',
            amount_variance_summary: 'Amount variance: {{count}}',
            work_link: 'Record work',
            learn_link: 'Review learning'
          },
          compare_variance: 'Compare variance',
          custom_plan_name: 'Plan: {{name}}',
          farm_fallback: 'Farm #{{id}}',
          year_label: 'Year {{year}}',
          status: {
            pending: 'Pending',
            completed: 'Completed'
          },
          public_plan_handoff_banner: {
            title: 'Save your public plan',
            lead: 'Sign in saved a draft — add it to your account.',
            save_cta: 'Save now',
            view_results: 'View results',
            dismiss: 'Dismiss'
          }
        }
      },
      common: { cancel: 'Cancel', delete: 'Delete', show: 'Show' }
    });
    translateService.use('en');

    Object.defineProperty(component, 'cdr', { value: cdr });
  });

  afterEach(() => {
    clearPendingPublicPlanSave();
    publicPlanStore.state.planId = null;
  });

  const planWithGap = (
    overrides: Partial<PlanListPlan> = {}
  ): PlanListPlan => ({
    id: 1,
    name: 'Plan A',
    status: 'pending',
    farm_id: 1,
    farm_name: 'Farm A',
    plan_year: 2026,
    inputGap: { unrecordedCount: 0, actionRequiredCount: 0, structuredUnrecordedCount: 0, amountVarianceCount: 0 },
    ...overrides
  });

  it('implements View control getter/setter', () => {
    const state: PlanListViewState = {
      loading: false,
      error: null,
      errorIsWarmup: false,
      warmupMessageKey: null,
      plans: [],
      pendingUndoToast: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null,
      savingPublicPlan: false,
      resolvedHandoffPlanId: null
    };
    component.control = state;
    expect(component.control).toEqual(state);
  });

  it('uses div.page-main instead of nested main landmark', async () => {
    await renderPlans([]);
    expect(fixture.nativeElement.querySelector('main')).toBeNull();
    const pageMain = fixture.nativeElement.querySelector('.page-main');
    expect(pageMain).toBeTruthy();
    expect(pageMain?.tagName).toBe('DIV');
  });

  it('calls markForCheck when control is updated', () => {
    const state: PlanListViewState = {
      loading: false,
      error: null,
      errorIsWarmup: false,
      warmupMessageKey: null,
      plans: [],
      pendingUndoToast: null,
      pendingErrorFlash: null,
      pendingSuccessFlash: null,
      pendingNavigation: null,
      savingPublicPlan: false,
      resolvedHandoffPlanId: null
    };
    component.control = state;
    expect(cdr.markForCheck).toHaveBeenCalled();
  });

  it('calls useCase.execute on load', () => {
    component.load();
    expect(loadUseCase.execute).toHaveBeenCalled();
  });

  it('refreshAfterUndo triggers loadUseCase', () => {
    component.refreshAfterUndo();
    expect(loadUseCase.execute).toHaveBeenCalled();
  });

  it('deletePlan opens confirm dialog before calling deleteUseCase', async () => {
    await renderPlans([planWithGap({ id: 12, name: 'Plan A' })]);
    component.deleteConfirmDialogRef = {
      nativeElement: { showModal: vi.fn(), close: vi.fn() }
    } as never;

    component.deletePlan(12);

    expect(component.deleteConfirmDialogRef?.nativeElement.showModal).toHaveBeenCalled();
    expect(deleteUseCase.execute).not.toHaveBeenCalled();

    component.confirmDeletePlan();
    expect(deleteUseCase.execute).toHaveBeenCalledWith({
      planId: 12,
      onAfterUndo: expect.any(Function)
    });
  });

  it('onAfterUndo callback triggers refreshAfterUndo', () => {
    component.deleteConfirmDialogRef = {
      nativeElement: { showModal: vi.fn(), close: vi.fn() }
    } as never;
    component.deletePlan(42);
    component.confirmDeletePlan();

    const executeCall = deleteUseCase.execute.mock.calls[0][0];
    expect(executeCall.onAfterUndo).toBeDefined();

    executeCall.onAfterUndo!();

    expect(loadUseCase.execute).toHaveBeenCalledTimes(1);
  });

  it('ngOnInit sets view on presenter and calls load', () => {
    component.ngOnInit();
    expect(presenter.setView).toHaveBeenCalledWith(component);
    expect(loadUseCase.execute).toHaveBeenCalled();
  });

  it('uses standard page-header without inline create CTA', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        loading: false,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [planWithGap()],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
        resolvedHandoffPlanId: null
      };
      fixture.detectChanges();
      await fixture.whenStable();
      const header = fixture.nativeElement.querySelector('.page-header');
      expect(header).toBeTruthy();
      expect(header.classList.contains('page-header--with-action')).toBe(false);
      expect(header.querySelector('.btn-primary')).toBeNull();
    } finally {
      loadSpy.mockRestore();
    }
  });

  it('shows create plan link in section-card header actions when plans exist', async () => {
    const nativeElement = await renderPlans([planWithGap()]);
    const link = nativeElement.querySelector('.section-card__header-actions .btn-primary');
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toContain('/plans/new');
  });

  it('shows detail and delete actions in overflow menu on plan cards', async () => {
    const nativeElement = await renderPlans([planWithGap()]);
    const trigger = nativeElement.querySelector(
      '[data-testid="plan-overflow-menu-trigger"]'
    ) as HTMLButtonElement;
    trigger.click();
    fixture.detectChanges();
    await fixture.whenStable();

    const showLink = nativeElement.querySelector('.plan-list__show-link');
    const danger = nativeElement.querySelector('.plan-overflow-menu__item--danger');
    expect(showLink).toBeTruthy();
    expect(showLink.getAttribute('href')).toContain('/plans/1');
    expect(danger).toBeTruthy();
  });

  it('shows empty state with create CTA when no plans', async () => {
    const nativeElement = await renderPlans([]);
    expect(nativeElement.querySelector('.plan-list-empty')).toBeTruthy();
    expect(nativeElement.querySelector('.plan-list-empty .btn-primary')).toBeTruthy();
  });

  it('shows public plan handoff in empty state when PublicPlanStore has planId', async () => {
    publicPlanStore.state.planId = 88;
    const nativeElement = await renderPlans([]);
    const handoffLink = nativeElement.querySelector('.plan-list-empty-handoff a') as HTMLAnchorElement;
    expect(handoffLink).toBeTruthy();
    expect(handoffLink.getAttribute('href')).toContain('/public-plans/results');
    expect(handoffLink.getAttribute('href')).toContain('planId=88');
  });

  it('hides public plan handoff when PublicPlanStore has no planId', async () => {
    publicPlanStore.state.planId = null;
    const nativeElement = await renderPlans([]);
    expect(nativeElement.querySelector('.plan-list-empty-handoff')).toBeNull();
  });

  it('shows post-login handoff banner when resolvedHandoffPlanId is set', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        ...component.control,
        loading: false,
        plans: [planWithGap()],
        resolvedHandoffPlanId: 55
      };
      fixture.detectChanges();
      await fixture.whenStable();

      expect(fixture.nativeElement.querySelector('.plan-list-handoff-banner')).toBeTruthy();
    } finally {
      loadSpy.mockRestore();
    }
  });

  it('savePublicPlanHandoff calls SavePublicPlanUseCase with resolved plan id', () => {
    component.control = {
      ...component.control,
      resolvedHandoffPlanId: 55,
      savingPublicPlan: false
    };

    component.savePublicPlanHandoff();

    expect(savePublicPlanUseCase.execute).toHaveBeenCalledWith({ planId: 55 });
    expect(component.control.savingPublicPlan).toBe(true);
  });

  it('links view results on handoff banner to public plan results with planId', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        ...component.control,
        loading: false,
        plans: [planWithGap()],
        resolvedHandoffPlanId: 55
      };
      fixture.detectChanges();
      await fixture.whenStable();

      const viewLink = fixture.nativeElement.querySelector(
        '.plan-list-handoff-banner a.btn-secondary'
      ) as HTMLAnchorElement;
      expect(viewLink).toBeTruthy();
      expect(viewLink.getAttribute('href')).toContain('/public-plans/results');
      expect(viewLink.getAttribute('href')).toContain('planId=55');
    } finally {
      loadSpy.mockRestore();
    }
  });

  it('does not start handoff save when plan id is missing or save already in progress', () => {
    component.control = {
      ...component.control,
      resolvedHandoffPlanId: null,
      savingPublicPlan: false
    };
    component.savePublicPlanHandoff();
    expect(savePublicPlanUseCase.execute).not.toHaveBeenCalled();

    component.control = {
      ...component.control,
      resolvedHandoffPlanId: 55,
      savingPublicPlan: true
    };
    component.savePublicPlanHandoff();
    expect(savePublicPlanUseCase.execute).not.toHaveBeenCalled();
  });

  it('dismisses handoff banner and clears PublicPlanStore when navigation is pending', () => {
    const router = TestBed.inject(Router);
    vi.spyOn(router, 'navigate').mockResolvedValue(true);

    component.control = {
      ...component.control,
      loading: false,
      plans: [],
      resolvedHandoffPlanId: 55
    };
    expect(component.showPublicPlanHandoffBanner).toBe(true);

    component.control = {
      ...component.control,
      pendingNavigation: { commands: ['/plans', 99] }
    };

    expect(component.showPublicPlanHandoffBanner).toBe(false);
    expect(publicPlanStore.reset).toHaveBeenCalled();
  });

  it('dismissHandoffBanner hides banner and clears PublicPlanStore', () => {
    component.control = {
      ...component.control,
      loading: false,
      plans: [],
      resolvedHandoffPlanId: 55
    };
    expect(component.showPublicPlanHandoffBanner).toBe(true);

    component.dismissHandoffBanner();

    expect(component.showPublicPlanHandoffBanner).toBe(false);
    expect(publicPlanStore.reset).toHaveBeenCalled();
  });

  it('shows initial setup link in empty state', async () => {
    const nativeElement = await renderPlans([]);
    const setupLink = nativeElement.querySelector(
      '.plan-list-empty-setup'
    ) as HTMLAnchorElement;
    expect(setupLink).toBeTruthy();
    expect(setupLink.getAttribute('href')).toBe('/onboarding');
  });

  it('displays plans in a flat list with farm name as card title', async () => {
    const plans: PlanListPlan[] = [
      planWithGap({ id: 1, name: 'Plan A', farm_name: 'Farm A' }),
      planWithGap({ id: 2, name: 'Plan B', status: 'completed', farm_id: 2, farm_name: 'Farm B' })
    ];

    const planTitles = (await renderPlans(plans)).querySelectorAll('.item-card__title');
    expect(planTitles).toHaveLength(2);
    expect(planTitles[0].textContent.trim()).toBe('Farm A');
    expect(planTitles[1].textContent.trim()).toBe('Farm B');
  });

  it('renders a flat card-list without farm group sections', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, farm_id: 1, farm_name: 'Farm A' }),
      planWithGap({ id: 2, farm_id: 2, farm_name: 'Farm B', name: 'Plan B' })
    ]);

    expect(nativeElement.querySelector('.card-list')).toBeTruthy();
    expect(nativeElement.querySelector('.plan-list__farm-group')).toBeNull();
    expect(nativeElement.querySelectorAll('.item-card')).toHaveLength(2);
  });

  it('shows custom plan name when it differs from the farm default', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, farm_id: 1, farm_name: '和歌山', name: 'メイン計画' })
    ]);

    expect(nativeElement.querySelector('.plan-list__custom-plan-name')?.textContent).toContain(
      'メイン計画'
    );
  });

  it('renders plan cards sorted by farm name', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, farm_id: 2, farm_name: 'Z Farm' }),
      planWithGap({ id: 2, farm_id: 1, farm_name: 'A Farm' })
    ]);

    const titles = [...nativeElement.querySelectorAll('.item-card__title')].map((el) =>
      el.textContent?.trim()
    );
    expect(titles).toEqual(['A Farm', 'Z Farm']);
  });

  it('shows farm fallback label when farm_name is missing', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, farm_id: 7, farm_name: undefined, name: 'Plan' })
    ]);

    expect(nativeElement.querySelector('.item-card__title')?.textContent?.trim()).toBe('Farm #7');
  });

  it('hides custom plan name when plan name matches farm name', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, farm_id: 1, farm_name: 'test', name: 'test' })
    ]);

    const customNameRow = nativeElement.querySelector('.plan-list__custom-plan-name');
    expect(customNameRow).toBeTruthy();
    expect(customNameRow?.textContent?.trim()).toBe('');
    expect(nativeElement.querySelector('.item-card__title')?.textContent?.trim()).toBe('test');
  });

  it('shows plan_year and status on each plan card', async () => {
    const nativeElement = await renderPlans([
      planWithGap({ id: 1, plan_year: 2025, status: 'pending' })
    ]);

    expect(nativeElement.querySelector('.plan-list__plan-year')?.textContent).toContain('2025');
    expect(nativeElement.querySelector('.plan-list__plan-status')?.textContent).toContain('Pending');
  });

  it('plan status badge uses secondary text color for contrast on surface-alt background', async () => {
    const nativeElement = await renderPlans([planWithGap({ id: 1, status: 'failed' })]);
    const status = nativeElement.querySelector('.plan-list__plan-status') as HTMLElement;
    expect(status).toBeTruthy();

    const styles = getComputedStyle(status);
    expect(styles.color).toBe('var(--color-text-secondary)');
  });

  it('links compare variance on each plan card to /work/variance with farm filter', async () => {
    const nativeElement = await renderPlans([planWithGap({ farm_id: 42, farm_name: 'Farm A' })]);

    const link = nativeElement.querySelector('.item-card__actions .plan-list__variance-link') as HTMLAnchorElement;
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toContain('/work/variance');
    expect(link.getAttribute('href')).toContain('farm_id=42');
  });

  it('delete button opens delete confirm dialog', async () => {
    const nativeElement = await renderPlans([planWithGap()]);
    component.deleteConfirmDialogRef = {
      nativeElement: { showModal: vi.fn(), close: vi.fn() }
    } as never;
    const deleteSpy = vi.spyOn(component, 'deletePlan');

    const trigger = nativeElement.querySelector(
      '[data-testid="plan-overflow-menu-trigger"]'
    ) as HTMLButtonElement;
    trigger.click();
    fixture.detectChanges();
    await fixture.whenStable();

    const deleteButton = nativeElement.querySelector('.plan-overflow-menu__item--danger');
    (deleteButton as HTMLButtonElement).click();

    expect(deleteSpy).toHaveBeenCalledWith(1);
    expect(component.deleteConfirmDialogRef?.nativeElement.showModal).toHaveBeenCalled();
  });

  it('delete menu item uses danger text color', async () => {
    const nativeElement = await renderPlans([planWithGap()]);
    const trigger = nativeElement.querySelector(
      '[data-testid="plan-overflow-menu-trigger"]'
    ) as HTMLButtonElement;
    trigger.click();
    fixture.detectChanges();
    await fixture.whenStable();

    const deleteButton = nativeElement.querySelector(
      '.plan-overflow-menu__item--danger'
    ) as HTMLElement;
    expect(deleteButton).toBeTruthy();

    const styles = getComputedStyle(deleteButton);
    expect(styles.color).toBe('var(--color-error)');
  });

  it('shows amount variance in input gap summary when count is positive', async () => {
    const nativeElement = await renderPlans([
      planWithGap({
        inputGap: {
          unrecordedCount: 0,
          actionRequiredCount: 0,
          structuredUnrecordedCount: 0,
          amountVarianceCount: 4
        }
      })
    ]);

    const gapSummary = nativeElement.querySelector('.plan-list__gap-summary');
    expect(gapSummary?.textContent).toContain('Amount variance: 4');
  });

  it('shows input gap summary and work/learn links on plan cards', async () => {
    const nativeElement = await renderPlans([
      planWithGap({
        inputGap: { unrecordedCount: 3, actionRequiredCount: 2, structuredUnrecordedCount: 0, amountVarianceCount: 0 }
      })
    ]);

    const gapSummary = nativeElement.querySelector('.plan-list__gap-summary');
    expect(gapSummary?.textContent).toContain('Unrecorded: 3');
    expect(gapSummary?.textContent).toContain('Action required: 2');

    const trigger = nativeElement.querySelector(
      '[data-testid="plan-overflow-menu-trigger"]'
    ) as HTMLButtonElement;
    expect(trigger).toBeTruthy();
    trigger.click();
    fixture.detectChanges();
    await fixture.whenStable();

    const workLink = nativeElement.querySelector('.plan-list__work-link');
    const learnLink = nativeElement.querySelector('.plan-list__learn-link');
    expect(workLink).toBeTruthy();
    expect(workLink.getAttribute('href')).toContain('/plans/1/work');
    expect(learnLink).toBeTruthy();
    expect(learnLink.getAttribute('href')).toContain('/plans/1/learn');
  });

  it('uses plan-list card layout classes for uniform single-line rows', async () => {
    const nativeElement = await renderPlans([planWithGap()]);
    const card = nativeElement.querySelector('.plan-list__card');
    const body = nativeElement.querySelector('.plan-list__card-body') as HTMLElement;
    expect(card?.classList.contains('item-card')).toBe(true);
    expect(body.classList.contains('item-card__body--uniform')).toBe(true);
    expect(nativeElement.querySelector('.item-card__title--single-line.plan-list__card-title')).toBeTruthy();
    expect(nativeElement.querySelector('.item-card__meta--single-line.plan-list__gap-summary')).toBeTruthy();
    expect(nativeElement.querySelector('.item-card__meta--single-line.plan-list__custom-plan-name')).toBeTruthy();
  });

  it('keeps gap summary row in DOM when inputGap is null for consistent card height', async () => {
    const nativeElement = await renderPlans([planWithGap({ inputGap: null })]);
    const gapRow = nativeElement.querySelector('.plan-list__gap-summary');
    expect(gapRow).toBeTruthy();
    expect(gapRow?.textContent?.trim()).toBe('');
  });

  it('shows card-list skeleton while loading instead of text-only spinner', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        loading: true,
        error: null,
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
        resolvedHandoffPlanId: null
      };
      fixture.detectChanges();
      await fixture.whenStable();

      expect(fixture.nativeElement.querySelector('app-card-list-skeleton')).toBeTruthy();
      expect(fixture.nativeElement.querySelector('app-backend-warmup-loading')).toBeTruthy();
    } finally {
      loadSpy.mockRestore();
    }
  });

  it('shows warmup loading UI when presenter sets errorIsWarmup', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        loading: false,
        error: BACKEND_WARMUP_I18N.database,
        errorIsWarmup: true,
        warmupMessageKey: BACKEND_WARMUP_I18N.database,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
        resolvedHandoffPlanId: null
      };
      fixture.detectChanges();
      await fixture.whenStable();

      expect(fixture.nativeElement.querySelector('app-card-list-skeleton')).toBeTruthy();
      expect(fixture.nativeElement.querySelector('app-backend-warmup-loading')).toBeTruthy();
      expect(fixture.nativeElement.querySelector('.page-alert-error')).toBeNull();
    } finally {
      loadSpy.mockRestore();
    }
  });

  it('shows error alert with retry button that reloads the plan list', async () => {
    const loadSpy = vi.spyOn(component, 'load').mockImplementation(() => {});
    try {
      component.control = {
        loading: false,
        error: 'common.api_error.generic',
        errorIsWarmup: false,
        warmupMessageKey: null,
        plans: [],
        pendingUndoToast: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        savingPublicPlan: false,
        resolvedHandoffPlanId: null
      };
      fixture.detectChanges();
      await fixture.whenStable();

      const alert = fixture.nativeElement.querySelector('.page-alert-error[role="alert"]');
      expect(alert).toBeTruthy();
      expect(alert.textContent).toContain('common.api_error.generic');
      expect(fixture.nativeElement.querySelector('app-card-list-skeleton')).toBeNull();

      const retryBtn = fixture.nativeElement.querySelector('.plan-list__retry');
      expect(retryBtn).toBeTruthy();

      loadSpy.mockRestore();
      loadUseCase.execute.mockClear();
      retryBtn.click();
      expect(loadUseCase.execute).toHaveBeenCalled();
    } finally {
      loadSpy.mockRestore();
    }
  });
});
