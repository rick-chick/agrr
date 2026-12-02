import { Inject, Injectable, Optional } from '@angular/core';
import { apiErrorMessage } from '../../../core/api-error-message';
import { forkJoin, of } from 'rxjs';
import { ErrorDto } from '../../../domain/shared/error.dto';
import { FieldClimateGateway, FIELD_CLIMATE_GATEWAY } from './field-climate.gateway';
import {
  FetchFieldClimateDataRequestDto,
  LoadFieldClimateInputDto
} from './load-field-climate.dtos';
import { LoadFieldClimateInputPort } from './load-field-climate.input-port';
import {
  LoadFieldClimateOutputPort,
  LOAD_FIELD_CLIMATE_OUTPUT_PORT
} from './load-field-climate.output-port';
import { PLAN_GATEWAY, PlanGateway } from '../plan-gateway';
import { WORK_RECORD_GATEWAY, WorkRecordGateway } from '../work-record-gateway';
import {
  buildFieldClimateLatestImplementation,
  buildFieldClimateWorkDayMarkers,
  FieldClimateLatestImplementation,
  FieldClimateWorkDayMarker
} from '../../../domain/plans/field-climate-work-records';
import {
  collectTaskScheduleItemsForField,
  taskScheduleVarianceByItemId
} from '../../../domain/plans/task-schedule-variance-lookup';

@Injectable()
export class LoadFieldClimateUseCase implements LoadFieldClimateInputPort {
  constructor(
    @Inject(LOAD_FIELD_CLIMATE_OUTPUT_PORT)
    private readonly outputPort: LoadFieldClimateOutputPort,
    @Inject(FIELD_CLIMATE_GATEWAY)
    private readonly fieldClimateGateway: FieldClimateGateway,
    @Optional() @Inject(WORK_RECORD_GATEWAY)
    private readonly workRecordGateway: WorkRecordGateway | null,
    @Optional() @Inject(PLAN_GATEWAY)
    private readonly planGateway: PlanGateway | null
  ) {}

  execute(dto: LoadFieldClimateInputDto): void {
    const planId = dto.planId;
    const loadWorkbench = dto.planType === 'private' && planId != null;
    const workRecordGateway = this.workRecordGateway;
    const planGateway = this.planGateway;

    if (loadWorkbench && (!workRecordGateway || !planGateway)) {
      const errorDto: ErrorDto = {
        message: apiErrorMessage(
          new Error('work record and plan gateways are required when planId is set')
        )
      };
      this.outputPort.onError(errorDto);
      return;
    }

    const request: FetchFieldClimateDataRequestDto = {
      fieldCultivationId: dto.fieldCultivationId,
      planType: dto.planType,
      displayStartDate: dto.displayStartDate,
      displayEndDate: dto.displayEndDate
    };

    const workbench$ =
      loadWorkbench && planId != null && workRecordGateway != null && planGateway != null
        ? forkJoin({
            workRecords: workRecordGateway.listWorkRecords(planId, {
              field_cultivation_id: dto.fieldCultivationId
            }),
            taskSchedule: planGateway.getTaskSchedule(planId, {
              scope: 'plan',
              field_cultivation_id: dto.fieldCultivationId
            })
          })
        : of(null);

    forkJoin({
      climate: this.fieldClimateGateway.fetchFieldClimateData(request),
      workbench: workbench$
    }).subscribe({
      next: ({ climate, workbench }) => {
        let workDayMarkers: FieldClimateWorkDayMarker[] = [];
        let latestImplementation: FieldClimateLatestImplementation | null = null;
        if (workbench) {
          const scheduleItems = collectTaskScheduleItemsForField(
            workbench.taskSchedule.fields,
            dto.fieldCultivationId
          );
          const varianceByItemId = taskScheduleVarianceByItemId(scheduleItems);
          workDayMarkers = buildFieldClimateWorkDayMarkers(workbench.workRecords.work_records);
          latestImplementation = buildFieldClimateLatestImplementation(
            workbench.workRecords.work_records,
            varianceByItemId
          );
        }
        this.outputPort.present({
          climateData: climate,
          workDayMarkers,
          latestImplementation
        });
      },
      error: (err: unknown) => {
        const errorDto: ErrorDto = { message: apiErrorMessage(err) };
        this.outputPort.onError(errorDto);
      }
    });
  }
}