import { Injectable, inject } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';
import { PublicPlanOptimizingView } from '../../components/public-plans/public-plan-optimizing.view';
import { OptimizationFailureCategory } from '../../services/ux-analytics.events';
import { UxAnalyticsService } from '../../services/ux-analytics.service';
import { SubscribePublicPlanOptimizationOutputPort } from '../../usecase/public-plans/subscribe-public-plan-optimization.output-port';
import { PublicPlanOptimizationMessageDto } from '../../usecase/public-plans/subscribe-public-plan-optimization.dtos';
import { SyncPublicPlanAutoSavePendingOutputPort } from '../../usecase/public-plans/sync-public-plan-auto-save-pending.output-port';

const PHASE_FAILED_PREFIX = 'models.cultivation_plan.phase_failed.';
const PHASE_FAILED_DEFAULT_KEY = `${PHASE_FAILED_PREFIX}default`;
const PHASES_COMPLETED_KEY = 'models.cultivation_plan.phases.completed';

@Injectable()
export class PublicPlanOptimizingPresenter
  implements SubscribePublicPlanOptimizationOutputPort, SyncPublicPlanAutoSavePendingOutputPort
{
  private view: PublicPlanOptimizingView | null = null;

  private readonly translate = inject(TranslateService);
  private readonly uxAnalytics = inject(UxAnalyticsService);

  setView(view: PublicPlanOptimizingView): void {
    this.view = view;
  }

  private translateKey(key: string): string | null {
    const translated = this.translate.instant(key);
    return translated !== key ? translated : null;
  }

  /** Rust PassthroughTranslator may put i18n keys in phase_message; always resolve for display. */
  private resolvePhaseMessage(
    dto: PublicPlanOptimizationMessageDto,
    prevMessage: string,
    status: string
  ): string {
    const key =
      dto.message_key ??
      (dto.phase_message?.startsWith('models.') ? dto.phase_message : undefined);

    if (status === 'failed') {
      return this.resolveFailedPhaseMessage(key, dto.phase_message, prevMessage);
    }

    if (key) {
      const translated = this.translateKey(key);
      if (translated) {
        return translated;
      }
    }
    if (status === 'completed') {
      return (
        this.translateKey(PHASES_COMPLETED_KEY) ??
        (dto.phase_message && !dto.phase_message.startsWith('models.')
          ? dto.phase_message
          : prevMessage)
      );
    }
    return dto.phase_message ?? prevMessage;
  }

  private resolveFailedPhaseMessage(
    key: string | undefined,
    phaseMessage: string | undefined,
    prevMessage: string
  ): string {
    const inferredCategory = this.inferFailureCategoryFromTechnicalMessage(phaseMessage);
    if (inferredCategory) {
      const inferredKey = `${PHASE_FAILED_PREFIX}${inferredCategory}`;
      const translated = this.translateKey(inferredKey);
      if (translated) {
        return translated;
      }
    }

    const specificKey = this.resolveSpecificFailureKey(key, phaseMessage);
    if (specificKey) {
      const translated = this.translateKey(specificKey);
      if (translated) {
        return translated;
      }
    }

    if (key?.startsWith('models.cultivation_plan.phases.')) {
      const translated = this.translateKey(PHASE_FAILED_DEFAULT_KEY);
      if (translated) {
        return translated;
      }
    }

    return (
      this.translateKey(PHASE_FAILED_DEFAULT_KEY) ??
      this.translateKey('public_plans.optimizing.error.title') ??
      prevMessage
    );
  }

  private inferFailureCategoryFromTechnicalMessage(
    phaseMessage: string | undefined
  ): string | undefined {
    if (!phaseMessage || phaseMessage.startsWith('models.')) {
      return undefined;
    }
    const normalized = phaseMessage.toLowerCase();
    if (normalized.includes('timeout') || normalized.includes('timed out')) {
      return 'timeout';
    }
    if (normalized.includes('fetch_weather') || normalized.includes('fetching_weather')) {
      return 'fetching_weather';
    }
    if (normalized.includes('predict') || normalized.includes('forecast')) {
      return 'predicting_weather';
    }
    if (normalized.includes('task_schedule')) {
      return 'task_schedule_generation';
    }
    if (normalized.includes('optimiz')) {
      return 'optimizing';
    }
    return undefined;
  }

  private resolveFailureHint(
    key: string | undefined,
    phaseMessage: string | undefined
  ): string {
    const category =
      this.extractFailureCategory(key, phaseMessage) ??
      this.inferFailureCategoryFromTechnicalMessage(phaseMessage) ??
      'default';
    const hintKey = `public_plans.optimizing.error.hints.${category}`;
    return (
      this.translateKey(hintKey) ??
      this.translateKey('public_plans.optimizing.error.hints.default') ??
      ''
    );
  }

  private resolveSpecificFailureKey(
    key: string | undefined,
    phaseMessage: string | undefined
  ): string | undefined {
    if (key?.startsWith(PHASE_FAILED_PREFIX) && key !== PHASE_FAILED_DEFAULT_KEY) {
      return key;
    }
    if (
      phaseMessage?.startsWith(PHASE_FAILED_PREFIX) &&
      phaseMessage !== PHASE_FAILED_DEFAULT_KEY
    ) {
      return phaseMessage;
    }
    return undefined;
  }

  private extractFailureCategory(
    key: string | undefined,
    phaseMessage: string | undefined
  ): string | undefined {
    for (const candidate of [key, phaseMessage]) {
      if (!candidate?.startsWith(PHASE_FAILED_PREFIX)) {
        continue;
      }
      const suffix = candidate.slice(PHASE_FAILED_PREFIX.length);
      if (suffix && suffix !== 'default') {
        return suffix;
      }
    }
    return undefined;
  }

  private resolveFailureCategory(
    key: string | undefined,
    phaseMessage: string | undefined
  ): OptimizationFailureCategory {
    const category =
      this.extractFailureCategory(key, phaseMessage) ??
      this.inferFailureCategoryFromTechnicalMessage(phaseMessage);
    return (category ?? 'default') as OptimizationFailureCategory;
  }

  private trackOptimizationLifecycle(
    prevStatus: string,
    nextStatus: string,
    failureCategory?: OptimizationFailureCategory
  ): void {
    if (nextStatus === 'completed' && prevStatus !== 'completed') {
      this.uxAnalytics.trackOptimizationLifecycle({
        phase: 'completed',
        flow: 'public_plans',
        job_scenario: 'J3'
      });
      return;
    }

    if (nextStatus === 'failed' && prevStatus !== 'failed') {
      this.uxAnalytics.trackOptimizationLifecycle({
        phase: 'failed',
        flow: 'public_plans',
        job_scenario: 'J3',
        failure_category: failureCategory ?? 'default'
      });
    }
  }

  present(dto: PublicPlanOptimizationMessageDto): void {
    if (!this.view) throw new Error('Presenter: view not set');
    const prev = this.view.control;
    const nextStatus = dto.status ?? prev.status;
    if (prev.status === 'completed' && nextStatus !== 'completed') {
      return;
    }
    if (prev.progress >= 100 && nextStatus === 'failed') {
      return;
    }
    const nextPhaseMessage = this.resolvePhaseMessage(dto, prev.phaseMessage, nextStatus);
    const failureCategory =
      nextStatus === 'failed'
        ? this.resolveFailureCategory(dto.message_key, dto.phase_message)
        : undefined;
    const failureHint =
      nextStatus === 'failed'
        ? this.resolveFailureHint(dto.message_key, dto.phase_message)
        : undefined;
    this.trackOptimizationLifecycle(prev.status, nextStatus, failureCategory);
    this.view.control = {
      status: nextStatus,
      progress: typeof dto.progress === 'number' ? dto.progress : prev.progress,
      phaseMessage: nextPhaseMessage,
      failureHint,
      failureCategory,
      pendingAutoSaveActive: prev.pendingAutoSaveActive
    };
    if (nextStatus === 'completed') {
      this.view.onOptimizationCompleted?.();
    }
  }

  presentConnectionLost(): void {
    if (!this.view) throw new Error('Presenter: view not set');
    const prev = this.view.control;
    if (prev.status === 'completed' || prev.status === 'optimizing' || prev.progress >= 100) {
      return;
    }
    const phaseMessage =
      this.translateKey('public_plans.optimizing.error.connection_lost') ??
      this.translateKey('public_plans.optimizing.error.title') ??
      prev.phaseMessage;
    const failureHint =
      this.translateKey('public_plans.optimizing.error.hints.default') ?? undefined;
    this.trackOptimizationLifecycle(prev.status, 'failed', 'connection_lost');
    this.view.control = {
      status: 'failed',
      progress: prev.progress,
      phaseMessage,
      failureHint,
      failureCategory: 'connection_lost',
      pendingAutoSaveActive: prev.pendingAutoSaveActive
    };
  }

  presentActive(active: boolean): void {
    if (!this.view) throw new Error('Presenter: view not set');
    this.view.control = {
      ...this.view.control,
      pendingAutoSaveActive: active
    };
  }
}
