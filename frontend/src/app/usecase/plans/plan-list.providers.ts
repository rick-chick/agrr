import { Provider } from '@angular/core';
import { PlanApiGateway } from '../../adapters/plans/plan-api.gateway';
import { PublicPlanApiGateway } from '../../adapters/public-plans/public-plan-api.gateway';
import { PlanListPresenter } from '../../adapters/plans/plan-list.presenter';
import { DeletePlanUseCase } from './delete-plan.usecase';
import { DELETE_PLAN_OUTPUT_PORT } from './delete-plan.output-port';
import { LOAD_PLAN_LIST_OUTPUT_PORT } from './load-plan-list.output-port';
import { LoadPlanListUseCase } from './load-plan-list.usecase';
import { PLAN_GATEWAY } from './plan-gateway';
import { SavePublicPlanUseCase } from '../public-plans/save-public-plan.usecase';
import { SAVE_PUBLIC_PLAN_OUTPUT_PORT } from '../public-plans/save-public-plan.output-port';
import { PUBLIC_PLAN_GATEWAY } from '../public-plans/public-plan-gateway';
import { PUBLIC_PLAN_SESSION_PORT } from '../public-plans/public-plan-session.port';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';

export const PLAN_LIST_PROVIDERS: readonly Provider[] = [
  PlanListPresenter,
  LoadPlanListUseCase,
  DeletePlanUseCase,
  SavePublicPlanUseCase,
  { provide: LOAD_PLAN_LIST_OUTPUT_PORT, useExisting: PlanListPresenter },
  { provide: DELETE_PLAN_OUTPUT_PORT, useExisting: PlanListPresenter },
  { provide: SAVE_PUBLIC_PLAN_OUTPUT_PORT, useExisting: PlanListPresenter },
  { provide: PLAN_GATEWAY, useClass: PlanApiGateway },
  { provide: PUBLIC_PLAN_GATEWAY, useClass: PublicPlanApiGateway },
  { provide: PUBLIC_PLAN_SESSION_PORT, useExisting: PublicPlanStore }
];

export { PlanListPresenter } from '../../adapters/plans/plan-list.presenter';
