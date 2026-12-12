import { describe, expect, it, vi } from 'vitest';
import { of, throwError } from 'rxjs';
import { LoadPublicPlanTaskSchedulePreviewUseCase } from './load-public-plan-task-schedule-preview.usecase';
import { LoadPublicPlanTaskSchedulePreviewOutputPort } from './load-public-plan-task-schedule-preview.output-port';
import { PublicPlanGateway } from './public-plan-gateway';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';

describe('LoadPublicPlanTaskSchedulePreviewUseCase', () => {
  const preview: PublicPlanTaskSchedulePreview = {
    items: [
      {
        scheduled_date: '2026-06-01',
        task_name: '作業',
        crop_name: 'トマト',
        category: 'general'
      }
    ],
    total_count: 1,
    remaining_count: 0,
    task_schedule_sync_state: 'ready'
  };

  function buildSut() {
    const output: LoadPublicPlanTaskSchedulePreviewOutputPort = {
      present: vi.fn(),
      onError: vi.fn(),
      onEmpty: vi.fn()
    };
    const gateway = {
      getTaskSchedulePreview: vi.fn()
    } as unknown as PublicPlanGateway;
    const useCase = new LoadPublicPlanTaskSchedulePreviewUseCase(output, gateway);
    return { useCase, output, gateway };
  }

  it('presents preview when gateway succeeds', () => {
    const { useCase, output, gateway } = buildSut();
    vi.mocked(gateway.getTaskSchedulePreview).mockReturnValue(of(preview));

    useCase.execute({ planId: 7 });

    expect(gateway.getTaskSchedulePreview).toHaveBeenCalledWith(7);
    expect(output.present).toHaveBeenCalledWith(preview);
  });

  it('calls onEmpty when preview has no items', () => {
    const { useCase, output, gateway } = buildSut();
    vi.mocked(gateway.getTaskSchedulePreview).mockReturnValue(
      of({ ...preview, items: [], total_count: 0, remaining_count: 0 })
    );

    useCase.execute({ planId: 7 });

    expect(output.onEmpty).toHaveBeenCalled();
    expect(output.present).not.toHaveBeenCalled();
  });

  it('presents preview when total_count is positive even if items array is empty', () => {
    const { useCase, output, gateway } = buildSut();
    const emptyItemsPreview: PublicPlanTaskSchedulePreview = {
      items: [],
      total_count: 3,
      remaining_count: 3,
      task_schedule_sync_state: 'syncing'
    };
    vi.mocked(gateway.getTaskSchedulePreview).mockReturnValue(of(emptyItemsPreview));

    useCase.execute({ planId: 7 });

    expect(output.present).toHaveBeenCalledWith(emptyItemsPreview);
    expect(output.onEmpty).not.toHaveBeenCalled();
  });

  it('calls onError when gateway fails', () => {
    const { useCase, output, gateway } = buildSut();
    vi.mocked(gateway.getTaskSchedulePreview).mockReturnValue(
      throwError(() => new Error('network'))
    );

    useCase.execute({ planId: 7 });

    expect(output.onError).toHaveBeenCalled();
  });
});