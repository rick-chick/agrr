import { Component, OnInit, inject, ChangeDetectorRef, ElementRef, ViewChild, HostListener } from '@angular/core';
import { CommonModule } from '@angular/common';
import { Router, RouterLink } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { PlanDisplayNamePipe } from '../../core/plan-display-name.pipe';
import { PlanListView, PlanListViewState } from './plan-list.view';
import { LoadPlanListUseCase } from '../../usecase/plans/load-plan-list.usecase';
import { DeletePlanUseCase } from '../../usecase/plans/delete-plan.usecase';
import { PlanListPresenter, PLAN_LIST_PROVIDERS } from '../../usecase/plans/plan-list.providers';
import { UndoToastService } from '../../services/undo-toast.service';
import { FlashMessageService } from '../../services/flash-message.service';
import { applyPendingUndoToastViewEffects } from '../../core/view-effects/pending-undo-toast-view.effects';
import { applyPendingErrorFlashViewEffects } from '../../core/view-effects/pending-error-flash-view.effects';
import { applyPendingFlashAndNavigationViewEffects } from '../../core/view-effects/pending-success-flash-view.effects';
import { SavePublicPlanUseCase } from '../../usecase/public-plans/save-public-plan.usecase';
import { peekPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';
import { CardListSkeletonComponent } from '../shared/skeleton/card-list-skeleton.component';
import {
  planListCardTitle,
  shouldShowCustomPlanName,
  sortPlansForList
} from '../../domain/plans/plan-list-display';
import type { PlanListPlan } from '../../domain/plans/plan-list-plan';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { BackendWarmupLoadingComponent } from '../shared/backend-warmup-loading/backend-warmup-loading.component';

const initialControl: PlanListViewState = {
  loading: true,
  error: null,
  errorIsWarmup: false,
  warmupMessageKey: null,
  plans: [],
  pendingUndoToast: null,
  pendingErrorFlash: null,
  pendingSuccessFlash: null,
  pendingNavigation: null,
  savingPublicPlan: false
};

@Component({
  selector: 'app-plan-list',
  standalone: true,
  imports: [CommonModule, RouterLink, TranslateModule, PlanDisplayNamePipe, CardListSkeletonComponent, BackendWarmupLoadingComponent],
  providers: [...PLAN_LIST_PROVIDERS],
  template: `
    <div class="page-main">
      <header class="page-header">
        <h1 id="page-title" class="page-title">{{ 'plans.index.title' | translate }}</h1>
        <p class="page-description">{{ 'plans.index.description' | translate }}</p>
      </header>
      <section class="section-card" aria-labelledby="page-title">
        @if (showPublicPlanHandoffBanner) {
          <aside
            class="plan-list-handoff-banner"
            role="region"
            [attr.aria-label]="'plans.index.public_plan_handoff_banner.title' | translate"
          >
            <h2 class="plan-list-handoff-banner__title">
              {{ 'plans.index.public_plan_handoff_banner.title' | translate }}
            </h2>
            <p class="plan-list-handoff-banner__lead">
              {{ 'plans.index.public_plan_handoff_banner.lead' | translate }}
            </p>
            <div class="plan-list-handoff-banner__actions">
              <button
                type="button"
                class="btn btn-primary"
                [disabled]="control.savingPublicPlan"
                (click)="savePublicPlanHandoff()"
              >
                {{ 'plans.index.public_plan_handoff_banner.save_cta' | translate }}
              </button>
              <a
                class="btn btn-secondary"
                [routerLink]="['/public-plans/results']"
                [queryParams]="{ planId: resolvedHandoffPlanId() }"
              >
                {{ 'plans.index.public_plan_handoff_banner.view_results' | translate }}
              </a>
              <button type="button" class="btn-link plan-list-handoff-banner__dismiss" (click)="dismissHandoffBanner()">
                {{ 'plans.index.public_plan_handoff_banner.dismiss' | translate }}
              </button>
            </div>
          </aside>
        }
        @if (control.loading || control.errorIsWarmup) {
          <app-card-list-skeleton class="list-loading-skeleton" />
          <app-backend-warmup-loading
            [messageKey]="control.warmupMessageKey ?? 'common.backend_warmup.database'"
          />
        } @else if (control.error) {
          <div class="page-alert-error plan-list__error" role="alert">
            <p>{{ control.error | translate }}</p>
            <button type="button" class="btn btn-secondary plan-list__retry" (click)="load()">
              {{ 'plans.index.retry' | translate }}
            </button>
          </div>
        } @else if (control.plans.length === 0) {
          <div class="plan-list-empty">
            <p>{{ 'plans.index.no_plans' | translate }}</p>
            <p class="plan-list-empty-hint">{{ 'plans.index.no_plans_hint' | translate }}</p>
            <a routerLink="/plans/new" class="btn btn-primary">{{ 'plans.index.new_plan' | translate }}</a>
            <a routerLink="/onboarding" class="btn btn-secondary plan-list-empty-setup">{{
              'plans.index.initial_setup' | translate
            }}</a>
            <p class="plan-list-empty-secondary">
              <a routerLink="/public-plans/new">{{ 'plans.index.try_public_plans' | translate }}</a>
            </p>
            @if (publicPlanHandoffId) {
              <p class="plan-list-empty-handoff">
                <a
                  routerLink="/public-plans/results"
                  [queryParams]="{ planId: publicPlanHandoffId }"
                >
                  {{ 'plans.index.public_plan_handoff' | translate }}
                </a>
              </p>
            }
          </div>
        } @else {
          <div class="section-card__header-actions">
            <a routerLink="/plans/new" class="btn btn-primary">{{ 'plans.index.new_plan' | translate }}</a>
          </div>
          <ul class="card-list" role="list">
            @for (plan of sortedPlans(); track plan.id) {
              <li class="card-list__item">
                <article class="item-card plan-list__card">
                  <a
                    [routerLink]="['/plans', plan.id]"
                    class="item-card__body item-card__body--uniform plan-list__card-body"
                    [attr.title]="cardTitle(plan)"
                  >
                    <span class="item-card__title item-card__title--single-line plan-list__card-title">{{ cardTitle(plan) }}</span>
                    <span class="item-card__meta--single-line plan-list__plan-meta">
                      @if (plan.plan_year != null) {
                        <span class="plan-list__plan-year">
                          {{ 'plans.index.year_label' | translate: { year: plan.plan_year } }}
                        </span>
                      }
                      @if (plan.status) {
                        <span class="plan-list__plan-status">
                          {{ planStatusKey(plan.status) | translate }}
                        </span>
                      }
                    </span>
                    <span class="item-card__meta--single-line plan-list__gap-summary">
                      @if (plan.inputGap) {
                        {{
                          'plans.index.input_gap.unrecorded_summary'
                            | translate: { count: plan.inputGap.unrecordedCount }
                        }}
                        ·
                        {{
                          'plans.index.input_gap.action_required_summary'
                            | translate: { count: plan.inputGap.actionRequiredCount }
                        }}
                        @if (plan.inputGap.amountVarianceCount > 0) {
                          ·
                          {{
                            'plans.index.input_gap.amount_variance_summary'
                              | translate: { count: plan.inputGap.amountVarianceCount }
                          }}
                        }
                      }
                    </span>
                    <span class="item-card__meta--single-line plan-list__custom-plan-name">
                      @if (showCustomPlanName(plan)) {
                        {{
                          'plans.index.custom_plan_name'
                            | translate: { name: plan.name | planDisplayName }
                        }}
                      }
                    </span>
                  </a>
                  <div class="item-card__actions plan-list__card-actions">
                    <a
                      class="btn btn-secondary btn-sm plan-list__variance-link"
                      routerLink="/work/variance"
                      [queryParams]="{ farm_id: plan.farm_id }"
                    >
                      {{ 'plans.index.compare_variance' | translate }}
                    </a>
                    <div class="plan-overflow-menu" data-testid="plan-overflow-menu">
                      <button
                        type="button"
                        class="btn btn-secondary btn-sm plan-overflow-menu__trigger"
                        data-testid="plan-overflow-menu-trigger"
                        [attr.aria-expanded]="openMenuPlanId === plan.id"
                        [attr.aria-controls]="overflowMenuPanelId(plan.id)"
                        aria-haspopup="menu"
                        [attr.aria-label]="'plans.index.menu.more_actions' | translate"
                        (click)="toggleOverflowMenu(plan.id, $event)"
                      >
                        <svg class="plan-overflow-menu__icon" viewBox="0 0 24 24" aria-hidden="true">
                          <path
                            fill="currentColor"
                            d="M12 8c1.1 0 2-.9 2-2s-.9-2-2-2-2 .9-2 2 .9 2 2 2zm0 2c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm0 6c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2z"
                          />
                        </svg>
                      </button>
                      @if (openMenuPlanId === plan.id) {
                        <div
                          class="plan-overflow-menu__panel"
                          [id]="overflowMenuPanelId(plan.id)"
                          role="menu"
                          data-testid="plan-overflow-menu-panel"
                        >
                          <a
                            [routerLink]="['/plans', plan.id, 'work']"
                            class="plan-overflow-menu__item plan-list__work-link"
                            role="menuitem"
                            (click)="closeOverflowMenu()"
                          >
                            {{ 'plans.index.input_gap.work_link' | translate }}
                          </a>
                          <a
                            [routerLink]="['/plans', plan.id, 'learn']"
                            class="plan-overflow-menu__item plan-list__learn-link"
                            role="menuitem"
                            (click)="closeOverflowMenu()"
                          >
                            {{ 'plans.index.input_gap.learn_link' | translate }}
                          </a>
                          <a
                            [routerLink]="['/plans', plan.id]"
                            class="plan-overflow-menu__item plan-list__show-link"
                            role="menuitem"
                            (click)="closeOverflowMenu()"
                          >
                            {{ 'common.show' | translate }}
                          </a>
                          <button
                            type="button"
                            class="plan-overflow-menu__item plan-overflow-menu__item--danger"
                            role="menuitem"
                            (click)="deletePlanFromMenu(plan.id)"
                          >
                            {{ 'common.delete' | translate }}
                          </button>
                        </div>
                      }
                    </div>
                  </div>
                </article>
              </li>
            }
          </ul>
        }
      </section>
    </div>

    <dialog
      #deleteConfirmDialog
      class="confirm-dialog plan-list__delete-confirm"
      (cancel)="cancelDeleteConfirmDialog($event)"
      (click)="onDeleteConfirmDialogBackdropClick($event)"
    >
      @if (pendingDeletePlanId != null) {
        <p class="confirm-dialog__message">{{ 'plans.index.delete_confirm_message' | translate }}</p>
        <div class="confirm-dialog__actions">
          <button type="button" class="btn btn-secondary" (click)="cancelDeleteConfirmDialog()">
            {{ 'common.cancel' | translate }}
          </button>
          <button type="button" class="btn btn-danger" (click)="confirmDeletePlan()">
            {{ 'common.delete' | translate }}
          </button>
        </div>
      }
    </dialog>

  `,
  styleUrls: ['./plan-list.component.css']
})
export class PlanListComponent implements PlanListView, OnInit {
  private readonly loadUseCase = inject(LoadPlanListUseCase);
  private readonly deleteUseCase = inject(DeletePlanUseCase);
  private readonly presenter = inject(PlanListPresenter);
  private readonly undoToast = inject(UndoToastService);
  private readonly flashMessage = inject(FlashMessageService);
  private readonly publicPlanStore = inject(PublicPlanStore);
  private readonly savePublicPlanUseCase = inject(SavePublicPlanUseCase);
  private readonly router = inject(Router);
  private readonly translate = inject(TranslateService);
  private readonly cdr = inject(ChangeDetectorRef);

  private handoffDismissed = false;

  @ViewChild('deleteConfirmDialog') deleteConfirmDialogRef?: ElementRef<HTMLDialogElement>;

  pendingDeletePlanId: number | null = null;
  openMenuPlanId: number | null = null;

  readonly showCustomPlanName = shouldShowCustomPlanName;

  private sortedPlansCache: PlanListPlan[] | null = null;
  private sortedPlansSource: PlanListPlan[] | null = null;

  get publicPlanHandoffId(): number | null {
  return this.resolvedHandoffPlanId();
  }

  get showPublicPlanHandoffBanner(): boolean {
    return !this.handoffDismissed && this.resolvedHandoffPlanId() !== null;
  }

  resolvedHandoffPlanId(): number | null {
    const pending = peekPendingPublicPlanSave();
    if (pending?.planId && pending.planId > 0) {
      return pending.planId;
    }
    const planId = this.publicPlanStore.state.planId;
    return planId != null && planId > 0 ? planId : null;
  }

  savePublicPlanHandoff(): void {
    const planId = this.resolvedHandoffPlanId();
    if (!planId || this.control.savingPublicPlan) {
      return;
    }
    this.control = {
      ...this.control,
      savingPublicPlan: true,
      pendingErrorFlash: null
    };
    this.savePublicPlanUseCase.execute({ planId });
  }

  dismissHandoffBanner(): void {
    this.handoffDismissed = true;
    this.publicPlanStore.reset();
  }

  private _control: PlanListViewState = initialControl;
  get control(): PlanListViewState {
    return this._control;
  }
  set control(value: PlanListViewState) {
    if (value.pendingNavigation) {
      this.publicPlanStore.reset();
      this.handoffDismissed = true;
    }
    const next = applyPendingFlashAndNavigationViewEffects(
      applyPendingUndoToastViewEffects(
        applyPendingErrorFlashViewEffects(value, { flash: this.flashMessage }),
        { toast: this.undoToast }
      ),
      { flash: this.flashMessage, router: this.router }
    );
    this._control = next;
    this.cdr.markForCheck();
  }

  ngOnInit(): void {
    this.presenter.setView(this);
    this.load();
  }

  load(): void {
    this.control = { ...this.control, loading: true };
    this.loadUseCase.execute();
  }

  sortedPlans(): PlanListPlan[] {
    const plans = this.control.plans;
    if (this.sortedPlansSource === plans && this.sortedPlansCache) {
      return this.sortedPlansCache;
    }
    this.sortedPlansSource = plans;
    this.sortedPlansCache = sortPlansForList(plans);
    return this.sortedPlansCache;
  }

  cardTitle(plan: PlanListPlan): string {
    return planListCardTitle(
      plan,
      this.translate.instant('plans.index.farm_fallback', { id: plan.farm_id })
    );
  }

  planStatusKey(status: string): string {
    return `plans.index.status.${status}`;
  }

  refreshAfterUndo(): void {
    this.loadUseCase.execute();
  }

  deletePlan(planId: number): void {
    this.closeOverflowMenu();
    this.pendingDeletePlanId = planId;
    this.deleteConfirmDialogRef?.nativeElement?.showModal();
  }

  deletePlanFromMenu(planId: number): void {
    this.closeOverflowMenu();
    this.deletePlan(planId);
  }

  toggleOverflowMenu(planId: number, event: MouseEvent): void {
    event.stopPropagation();
    this.openMenuPlanId = this.openMenuPlanId === planId ? null : planId;
  }

  closeOverflowMenu(): void {
    this.openMenuPlanId = null;
  }

  overflowMenuPanelId(planId: number): string {
    return `plan-overflow-menu-panel-${planId}`;
  }

  @HostListener('document:click', ['$event'])
  onDocumentClick(event: MouseEvent): void {
    this.dismissOverflowMenuIfOutside(event.target);
  }

  @HostListener('document:keydown', ['$event'])
  onDocumentKeydown(event: KeyboardEvent): void {
    if (this.openMenuPlanId === null || event.key !== 'Escape') {
      return;
    }
    event.preventDefault();
    this.closeOverflowMenu();
  }

  private dismissOverflowMenuIfOutside(target: EventTarget | null): void {
    if (this.openMenuPlanId === null) {
      return;
    }
    if (target instanceof Element && target.closest('[data-testid="plan-overflow-menu"]')) {
      return;
    }
    this.closeOverflowMenu();
  }

  confirmDeletePlan(): void {
    if (this.pendingDeletePlanId == null) {
      return;
    }
    const planId = this.pendingDeletePlanId;
    this.pendingDeletePlanId = null;
    this.deleteConfirmDialogRef?.nativeElement?.close();
    this.deleteUseCase.execute({
      planId,
      onAfterUndo: () => this.refreshAfterUndo()
    });
  }

  cancelDeleteConfirmDialog(event?: Event): void {
    event?.preventDefault();
    this.pendingDeletePlanId = null;
    this.deleteConfirmDialogRef?.nativeElement?.close();
  }

  onDeleteConfirmDialogBackdropClick(event: MouseEvent): void {
    if (event.target === this.deleteConfirmDialogRef?.nativeElement) {
      this.cancelDeleteConfirmDialog();
    }
  }

}
