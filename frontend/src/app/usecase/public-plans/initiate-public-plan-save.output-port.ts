import { InjectionToken } from '@angular/core';

export interface InitiatePublicPlanSaveOutputPort {
  presentSignInRequired(dto: { returnToUrl: string }): void;
  presentError(dto: { message: string }): void;
}

export const INITIATE_PUBLIC_PLAN_SAVE_OUTPUT_PORT = new InjectionToken<InitiatePublicPlanSaveOutputPort>(
  'INITIATE_PUBLIC_PLAN_SAVE_OUTPUT_PORT'
);