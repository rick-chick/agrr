import { InitiatePublicPlanSaveInputDto } from './initiate-public-plan-save.dtos';

export interface InitiatePublicPlanSaveInputPort {
  execute(dto: InitiatePublicPlanSaveInputDto): void;
}