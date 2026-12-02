import {
  ChangeDetectorRef,
  Component,
  NgZone,
  OnDestroy,
  OnInit,
  inject
} from '@angular/core';
import { CommonModule } from '@angular/common';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { take } from 'rxjs';
import { PublicPlanOptimizingView, PublicPlanOptimizingViewState } from './public-plan-optimizing.view';
import { SubscribePublicPlanOptimizationUseCase } from '../../usecase/public-plans/subscribe-public-plan-optimization.usecase';
import {
  PublicPlanOptimizingPresenter,
  PUBLIC_PLAN_OPTIMIZING_PROVIDERS
} from '../../usecase/public-plans/public-plan-optimizing.providers';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { localizePublicPlanReferenceFarmName } from '../../core/public-plan-reference-farm-name';
import { PublicPlanContextHeaderComponent } from './public-plan-context-header.component';
import { MasterContextCrumb } from '../masters/master-context-header/master-context-crumb';
import { RecoveryAction } from '../../services/ux-analytics.events';
import { UxAnalyticsService } from '../../services/ux-analytics.service';
import { AuthService } from '../../services/auth.service';
import { PreparePublicPlanAutoSavePendingUseCase } from '../../usecase/public-plans/prepare-public-plan-auto-save-pending.usecase';
import { SyncPublicPlanAutoSavePendingUseCase } from '../../usecase/public-plans/sync-public-plan-auto-save-pending.usecase';
import { SignInContextModalHostComponent } from '../shared/sign-in-context-modal/sign-in-context-modal-host.component';

const initialControl: PublicPlanOptimizingViewState = {
  status: 'pending',
  progress: 0,
  phaseMessage: '',
  failureHint: undefined,
  pendingAutoSaveActive: false
};

@Component({
  selector: 'app-public-plan-optimizing',
  standalone: true,
  imports: [
    CommonModule,
    RouterLink,
    TranslateModule,
    PublicPlanContextHeaderComponent,
    SignInContextModalHostComponent
  ],
  providers: [...PUBLIC_PLAN_OPTIMIZING_PROVIDERS],
  template: `
    <div class="page-main public-plans-wrapper pb-0">
      <h1 class="visually-hidden">{{ 'public_plans.title' | translate }}</h1>
      <div class="free-plans-container">
        <app-public-plan-context-header [crumbs]="contextCrumbs" />
        <div class="compact-header-card">
          <div class="compact-header-title">
            <span class="title-icon" aria-hidden="true">🌱</span>
            <span class="title-text">{{ 'public_plans.title' | translate }}</span>
            @if (control.status === 'failed') {
              <span class="status-badge failed">{{ 'public_plans.optimizing.status_badge_failed' | translate }}</span>
            } @else {
              <span class="status-badge optimizing">{{ 'public_plans.optimizing.status_badge' | translate }}</span>
            }
          </div>
          <div class="compact-subtitle">
            {{ displayFarmName(farm) }} · {{ 'public_plans.optimizing.crops_count' | translate: { count: selectedCropsCount } }}
          </div>
        </div>

        @if (control.status === 'failed') {
          <div
            class="page-alert-error public-plan-optimizing__error"
            role="alert"
          >
            <h2 class="public-plan-optimizing__error-title">
              {{ 'public_plans.optimizing.error.title' | translate }}
            </h2>
            <p>{{ control.phaseMessage }}</p>
            @if (control.failureHint) {
              <p class="public-plan-optimizing__failure-hint">{{ control.failureHint }}</p>
            }
            <div class="public-plan-optimizing__error-actions">
              <button type="button" class="btn btn-secondary public-plan-optimizing__retry" (click)="reload()">
                {{ 'public_plans.optimizing.error.reload' | translate }}
              </button>
              <a
                [routerLink]="['/public-plans/select-crop']"
                class="btn btn-secondary"
                (click)="onRecoveryAction('try_again')"
              >
                {{ 'public_plans.optimizing.error.try_again' | translate }}
              </a>
            </div>
            <p class="public-plan-optimizing__error-secondary">
              <a [routerLink]="['/public-plans/new']" (click)="onRecoveryAction('start_over')">
                {{ 'public_plans.optimizing.error.start_over' | translate }}
              </a>
            </p>
          </div>
        }

        @if (control.status !== 'failed' && (!auth.user() || control.pendingAutoSaveActive)) {
          <div class="public-plan-optimizing__auto-save-card" role="region">
            @if (control.pendingAutoSaveActive) {
              <p class="public-plan-optimizing__auto-save-status" role="status">
                {{ 'public_plans.optimizing.auto_save.status_active' | translate }}
              </p>
            } @else {
              <p>{{ 'public_plans.optimizing.auto_save.lead' | translate }}</p>
              <button
                type="button"
                class="btn btn-primary"
                (click)="openAutoSaveSignIn(autoSaveSignInModal)"
              >
                {{ 'public_plans.optimizing.auto_save.cta' | translate }}
              </button>
            }
          </div>
        }

        <div class="spacer-for-fixed-bar" [class.spacer-for-fixed-bar--hidden]="control.status === 'failed'"></div>
      </div>
    </div>

    <app-sign-in-context-modal-host
      #autoSaveSignInModal
      [showAutoSaveNotice]="true"
      (closed)="onAutoSaveSignInModalClosed()"
    />

    @if (control.status !== 'failed') {
    <div class="fixed-progress-bar">
      <div class="fixed-progress-container">
        <div class="progress-header">
          <div class="progress-label-with-spinner">
            <span class="spinner spinner-sm"></span>
            <div class="progress-info">
              <div class="progress-phase-message">
                {{
                  control.phaseMessage ||
                    ('public_plans.optimizing.progress.default_message' | translate)
                }}
              </div>
              <div class="progress-duration-hint">{{ 'public_plans.optimizing.progress.duration_hint' | translate }}</div>
            </div>
          </div>
          <div class="progress-elapsed-time">
            @if (elapsedTime < 60) {
              {{ 'public_plans.optimizing.progress.elapsed_time' | translate: { time: elapsedTime } }}
            } @else {
              {{ 'public_plans.optimizing.progress.elapsed_time_minute' | translate: { minutes: elapsedMinutes, seconds: elapsedSeconds } }}
            }
          </div>
        </div>
      </div>
    </div>
    }
  `,
  styleUrls: ['./public-plan.component.css']
})
export class PublicPlanOptimizingComponent implements PublicPlanOptimizingView, OnInit, OnDestroy {
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly useCase = inject(SubscribePublicPlanOptimizationUseCase);
  private readonly prepareAutoSavePendingUseCase = inject(PreparePublicPlanAutoSavePendingUseCase);
  private readonly syncAutoSavePendingUseCase = inject(SyncPublicPlanAutoSavePendingUseCase);
  private readonly presenter = inject(PublicPlanOptimizingPresenter);
  private readonly publicPlanStore = inject(PublicPlanStore);
  private readonly translate = inject(TranslateService);
  private readonly cdr = inject(ChangeDetectorRef);
  private readonly ngZone = inject(NgZone);
  private readonly uxAnalytics = inject(UxAnalyticsService);
  protected readonly auth = inject(AuthService);

  elapsedTime = 0;
  private timer: ReturnType<typeof setInterval> | null = null;

  get elapsedMinutes(): number {
    return Math.floor(this.elapsedTime / 60);
  }
  get elapsedSeconds(): number {
    return this.elapsedTime % 60;
  }

  get farm() {
    return this.publicPlanStore.state.farm;
  }

  displayFarmName(
    farm: { name: string; latitude: number; longitude: number; region?: string | null } | null | undefined
  ): string {
    if (!farm) {
      return '';
    }
    return localizePublicPlanReferenceFarmName(farm, (key) => this.translate.instant(key));
  }

  get selectedCropsCount() {
    return this.publicPlanStore.state.selectedCrops.length;
  }

  get contextCrumbs(): MasterContextCrumb[] {
    return [
      { labelKey: 'public_plans.breadcrumb_root', routerLink: ['/public-plans/new'] },
      { labelKey: 'public_plans.optimizing.breadcrumb' }
    ];
  }

  /** snapshot は遅延ルート初回描画でクエリ未確定になりうるため、初期化は queryParamMap で行う */
  private resolvedPlanId = 0;

  get planId(): number {
    return (
      this.resolvedPlanId ||
      Number(this.route.snapshot.queryParamMap.get('planId')) ||
      this.publicPlanStore.state.planId ||
      0
    );
  }

  private _control: PublicPlanOptimizingViewState = initialControl;
  get control(): PublicPlanOptimizingViewState {
    return this._control;
  }
  set control(value: PublicPlanOptimizingViewState) {
    this._control = value;
    this.cdr.markForCheck();
  }

  ngOnInit(): void {
    this.presenter.setView(this);
    const pid = this.resolvePlanIdFromNavigation();
    this.resolvedPlanId = pid;
    if (!pid) {
      this.control = {
        ...this.control,
        status: 'invalid_plan_id',
        progress: 0,
        phaseMessage: '',
        pendingAutoSaveActive: false
      };
      void this.router.navigate(['/public-plans/new']);
      return;
    }
    this.cdr.markForCheck();
    this.startTimer();
    this.useCase.execute({ planId: pid });
    this.syncAutoSavePendingState();
    this.auth.loadCurrentUser().pipe(take(1)).subscribe(() => this.syncAutoSavePendingState());
  }

  openAutoSaveSignIn(autoSaveSignInModal: SignInContextModalHostComponent): void {
    const result = this.prepareAutoSavePendingUseCase.execute(this.planId);
    if (!result.ok) {
      return;
    }
    autoSaveSignInModal.openWithCopy({
      titleKey: 'public_plans.optimizing.auto_save.modal_title',
      descriptionKey: 'public_plans.optimizing.auto_save.modal_description'
    });
  }

  onAutoSaveSignInModalClosed(): void {
    this.syncAutoSavePendingState();
  }

  private syncAutoSavePendingState(): void {
    this.syncAutoSavePendingUseCase.execute({
      planId: this.planId,
      isLoggedIn: this.auth.user() != null
    });
  }

  /** Playwright 直叩き・遅延ルートとも整合するよう URL とストアの両方から解決する */
  private resolvePlanIdFromNavigation(): number {
    try {
      const q = new URLSearchParams(globalThis.location?.search ?? '');
      const raw = q.get('planId');
      const fromUrl = raw !== null && raw !== '' ? Number(raw) : NaN;
      if (!Number.isNaN(fromUrl) && fromUrl > 0) {
        return fromUrl;
      }
    } catch {
      /* location が無い環境ではフォールバックへ */
    }
    const fromSnapshot = Number(this.route.snapshot.queryParamMap.get('planId'));
    if (!Number.isNaN(fromSnapshot) && fromSnapshot > 0) {
      return fromSnapshot;
    }
    const fromStore = this.publicPlanStore.state.planId;
    return fromStore && fromStore > 0 ? fromStore : 0;
  }

  onOptimizationCompleted(): void {
    this.router.navigate(['/public-plans/results'], { queryParams: { planId: this.planId } });
  }

  onRecoveryAction(recoveryAction: RecoveryAction): void {
    if (this.control.status !== 'failed') {
      return;
    }
    this.uxAnalytics.trackRecoveryAction({
      recovery_action: recoveryAction,
      failure_category: this.control.failureCategory ?? 'default',
      flow: 'public_plans'
    });
  }

  reload(): void {
    this.onRecoveryAction('reload');
    const pid = this.planId;
    if (!pid) {
      return;
    }
    this.control = {
      status: 'pending',
      progress: 0,
      phaseMessage: '',
      failureHint: undefined,
      pendingAutoSaveActive: this.control.pendingAutoSaveActive
    };
    this.useCase.execute({ planId: pid });
  }

  ngOnDestroy(): void {
    this.useCase.unsubscribe();
    this.stopTimer();
  }

  private startTimer(): void {
    this.timer = setInterval(() => {
      // Zone 外で setInterval が動く環境と、Default 戦略で markForCheck が自身に無効な点の両方を潰す
      this.ngZone.run(() => {
        this.elapsedTime++;
        this.cdr.detectChanges();
      });
    }, 1000);
  }

  private stopTimer(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }
}
