import { describe, expect, it, vi } from 'vitest';
import { PublicPlanTaskSchedulePreviewPresenter } from './public-plan-task-schedule-preview.presenter';
import { PublicPlanTaskSchedulePreview } from '../../domain/public-plans/public-plan-task-schedule-preview';
import { PublicPlanTaskSchedulePreviewView } from '../../components/public-plans/public-plan-task-schedule-preview.view';

describe('PublicPlanTaskSchedulePreviewPresenter', () => {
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

  function buildView() {
    const view: PublicPlanTaskSchedulePreviewView = {
      setPreview: vi.fn(),
      setPreviewError: vi.fn()
    };
    return view;
  }

  it('presents preview and clears error', () => {
    const presenter = new PublicPlanTaskSchedulePreviewPresenter();
    const view = buildView();
    presenter.setView(view);

    presenter.present(preview);

    expect(vi.mocked(view.setPreview)).toHaveBeenCalledWith(preview);
    expect(vi.mocked(view.setPreviewError)).toHaveBeenCalledWith(null);
  });

  it('clears preview on empty without setting error', () => {
    const presenter = new PublicPlanTaskSchedulePreviewPresenter();
    const view = buildView();
    presenter.setView(view);

    presenter.onEmpty();

    expect(vi.mocked(view.setPreview)).toHaveBeenCalledWith(null);
    expect(vi.mocked(view.setPreviewError)).toHaveBeenCalledWith(null);
  });

  it('surfaces i18n error key on load failure', () => {
    const presenter = new PublicPlanTaskSchedulePreviewPresenter();
    const view = buildView();
    presenter.setView(view);

    presenter.onError('common.api_error.not_found');

    expect(vi.mocked(view.setPreview)).toHaveBeenCalledWith(null);
    expect(vi.mocked(view.setPreviewError)).toHaveBeenCalledWith('common.api_error.not_found');
  });
});