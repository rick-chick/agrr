import { LoadPublicPlanTaskSchedulePreviewInputDto } from './load-public-plan-task-schedule-preview.dtos';

export interface LoadPublicPlanTaskSchedulePreviewInputPort {
  execute(dto: LoadPublicPlanTaskSchedulePreviewInputDto): void;
}