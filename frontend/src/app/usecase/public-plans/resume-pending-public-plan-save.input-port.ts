import { ResumePendingPublicPlanSaveInputDto } from './resume-pending-public-plan-save.dtos';

export interface ResumePendingPublicPlanSaveInputPort {
  execute(dto: ResumePendingPublicPlanSaveInputDto): void;
}