import { Inject, Injectable } from '@angular/core';
import { Channel } from 'actioncable';
import { SubscribePublicPlanOptimizationInputDto } from './subscribe-public-plan-optimization.dtos';
import { SubscribePublicPlanOptimizationInputPort } from './subscribe-public-plan-optimization.input-port';
import {
  SubscribePublicPlanOptimizationOutputPort,
  SUBSCRIBE_PUBLIC_PLAN_OPTIMIZATION_OUTPUT_PORT
} from './subscribe-public-plan-optimization.output-port';
import {
  PUBLIC_PLAN_OPTIMIZATION_GATEWAY,
  PublicPlanOptimizationGateway
} from './public-plan-optimization-gateway';

@Injectable()
export class SubscribePublicPlanOptimizationUseCase
  implements SubscribePublicPlanOptimizationInputPort
{
  private activeChannel: Channel | null = null;

  constructor(
    @Inject(SUBSCRIBE_PUBLIC_PLAN_OPTIMIZATION_OUTPUT_PORT)
    private readonly outputPort: SubscribePublicPlanOptimizationOutputPort,
    @Inject(PUBLIC_PLAN_OPTIMIZATION_GATEWAY)
    private readonly optimizationGateway: PublicPlanOptimizationGateway
  ) {}

  execute(dto: SubscribePublicPlanOptimizationInputDto): void {
    this.unsubscribe();
    const channel = this.optimizationGateway.subscribe(dto.planId, {
      received: (message) => this.outputPort.present(message),
      disconnected: () => this.outputPort.presentConnectionLost(),
      rejected: () => this.outputPort.presentConnectionLost()
    });
    this.activeChannel = channel;
    dto.onSubscribed?.(channel);
  }

  unsubscribe(): void {
    this.activeChannel?.unsubscribe();
    this.activeChannel = null;
  }
}
