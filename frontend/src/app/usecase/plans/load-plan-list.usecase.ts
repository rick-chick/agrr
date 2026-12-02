import { Inject, Injectable } from '@angular/core';
import { of } from 'rxjs';
import { map, switchMap } from 'rxjs/operators';
import { apiErrorI18nKey } from '../../core/api-error-i18n-key';
import type { PlanListPlan } from '../../domain/plans/plan-list-plan';
import { resolvePublicPlanHandoffPlanId } from '../../domain/public-plans/resolve-public-plan-handoff-plan-id';
import { peekPendingPublicPlanSave } from '../../services/public-plans/pending-public-plan-save';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { LoadPlanListInputPort } from './load-plan-list.input-port';
import { LoadPlanListOutputPort, LOAD_PLAN_LIST_OUTPUT_PORT } from './load-plan-list.output-port';
import { loadPlanListInputGapSummaries } from './load-plan-list-input-gap-summaries';
import { PLAN_GATEWAY, PlanGateway } from './plan-gateway';

@Injectable()
export class LoadPlanListUseCase implements LoadPlanListInputPort {
  constructor(
    @Inject(LOAD_PLAN_LIST_OUTPUT_PORT) private readonly outputPort: LoadPlanListOutputPort,
    @Inject(PLAN_GATEWAY) private readonly planGateway: PlanGateway,
    private readonly publicPlanStore: PublicPlanStore
  ) {}

  execute(): void {
    this.planGateway
      .listPlans()
      .pipe(
        switchMap((plans) => {
          const resolvedHandoffPlanId = resolvePublicPlanHandoffPlanId(
            peekPendingPublicPlanSave(),
            this.publicPlanStore.state.planId
          );

          if (plans.length === 0) {
            return of({
              plans: [] as PlanListPlan[],
              resolvedHandoffPlanId
            });
          }

          return loadPlanListInputGapSummaries(plans, this.planGateway).pipe(
            map((inputGapByPlanId) => ({
              plans: plans.map((plan) => ({
                ...plan,
                inputGap: inputGapByPlanId.get(plan.id) ?? null
              })),
              resolvedHandoffPlanId
            }))
          );
        })
      )
      .subscribe({
        next: (dto) => this.outputPort.present(dto),
        error: (err: unknown) =>
          this.outputPort.onError({
            message: apiErrorI18nKey(err),
            scope: 'load-plan-list'
          })
      });
  }
}
