import { HttpErrorResponse } from '@angular/common/http';
import { throwError, of } from 'rxjs';
import { vi } from 'vitest';
import { CreatePublicPlanUseCase } from './create-public-plan.usecase';
import { CreatePublicPlanOutputPort } from './create-public-plan.output-port';
import { PublicPlanGateway } from './public-plan-gateway';
import { CreatePublicPlanInputDto } from './create-public-plan.dtos';
import { PublicPlanSessionPort } from './public-plan-session.port';

const createPublicPlanSessionMock = (
  overrides: Partial<PublicPlanSessionPort> = {}
): PublicPlanSessionPort => ({
  setPlanId: vi.fn(),
  reset: vi.fn(),
  ensureSessionToken: () => 'test-session-token',
  ...overrides
});

describe('CreatePublicPlanUseCase', () => {
  it('calls outputPort.onSuccess and updates session planId when gateway succeeds', () => {
    const inputDto: CreatePublicPlanInputDto = {
      farmId: 1,
      farmSizeId: 'home_garden',
      cropIds: [1]
    };
    const gateway: PublicPlanGateway = {
      getFarms: () => of([]),
      getCrops: () => of([]),
      createPlan: () => of({ plan_id: 99 }),
      getTaskSchedulePreview: () => of({ items: [], total_count: 0, remaining_count: 0, task_schedule_sync_state: 'ready' }),
      savePlan: () => of({} as any)
    };
    const setPlanIdSpy = vi.fn();
    const publicPlanSession = createPublicPlanSessionMock({ setPlanId: setPlanIdSpy });
    let receivedPlanId: number | null = null;
    const outputPort: CreatePublicPlanOutputPort = {
      onError: () => {},
      onSuccess: (r) => {
        receivedPlanId = r.plan_id;
      }
    };
    const useCase = new CreatePublicPlanUseCase(outputPort, gateway, publicPlanSession);
    useCase.execute(inputDto);
    expect(receivedPlanId).toBe(99);
    expect(setPlanIdSpy).toHaveBeenCalledWith(99);
    expect(setPlanIdSpy).toHaveBeenCalledTimes(1);
  });

  /**
   * Rails は 422 で単一キー { error: "..." } を返す。
   * そのメッセージが onError に渡ることを断言（RED→GREEN で原因特定用）。
   */
  it('passes single error message from 422 response to onError', () => {
    const gateway: PublicPlanGateway = {
      getFarms: () => of([]),
      getCrops: () => of([]),
      getTaskSchedulePreview: () => of({ items: [], total_count: 0, remaining_count: 0, task_schedule_sync_state: 'ready' }),
      createPlan: () =>
        throwError(
          () =>
            new HttpErrorResponse({
              status: 422,
              error: { errors: ['作物を1つ以上選択してください。'] }
            })
        ),
      savePlan: () => of({} as any)
    };
    const publicPlanSession = createPublicPlanSessionMock();
    let receivedMessage: string | null = null;
    const outputPort: CreatePublicPlanOutputPort = {
      onError: (dto) => {
        receivedMessage = dto.message;
      },
      onSuccess: () => {}
    };
    const useCase = new CreatePublicPlanUseCase(outputPort, gateway, publicPlanSession);
    useCase.execute({
      farmId: 1,
      farmSizeId: 'home_garden',
      cropIds: []
    });
    expect(receivedMessage).toBe('作物を1つ以上選択してください。');
  });
});
