import { Component, EventEmitter, Input, OnChanges, Output, SimpleChanges } from '@angular/core';
import { CommonModule } from '@angular/common';
import { TranslateModule } from '@ngx-translate/core';
import { CultivationPlanData } from '../../domain/plans/cultivation-plan-data';
import type { WeatherRescheduleGanttOverlayBar } from '../../domain/plans/weather-reschedule-proposal-preview';
import { CultivationPlanContextType } from '../../domain/plans/cultivation-plan-context-type';
import { GanttVisibleRange } from '../../domain/plans/gantt-chart-layout';
import { resolveDeepLinkFieldCultivationId } from '../../domain/plans/plan-workbench-deep-link';
import { GanttChartComponent } from './gantt-chart.component';
import { PlanFieldClimateComponent } from './plan-field-climate.component';

export type CultivationSelectionEvent = {
  cultivationId: number;
  planType: CultivationPlanContextType;
};

/**
 * 計画詳細・public 結果で共有するガント＋気候パネル UI。
 * 栽培選択・表示期間の View 状態はここに閉じ、親はデータ取得と画面固有アクションのみ担う。
 */
@Component({
  selector: 'app-plan-gantt-climate-shell',
  standalone: true,
  imports: [CommonModule, GanttChartComponent, PlanFieldClimateComponent, TranslateModule],
  template: `
    <div class="plan-detail__layout">
      <div class="plan-detail__pane plan-detail__gantt">
        <app-gantt-chart
          [data]="data"
          [planType]="planType"
          [planId]="planId"
          [selectedCultivationId]="selectedCultivationId"
          [learningOrchestrationAdjust]="learningOrchestrationAdjust"
          [proposalOverlayBars]="proposalOverlayBars"
          (cultivationSelected)="handleCultivationSelection($event)"
          (visibleRangeChange)="handleVisibleRangeUpdate($event)"
          (adjustOrchestrationStarted)="adjustOrchestrationStarted.emit()"
          (planMutated)="planMutated.emit()"
        >
          <ng-content select="[ganttActionPrefix]" />
        </app-gantt-chart>
      </div>

      <div
        class="plan-detail__pane plan-detail__climate-panel"
        [class.plan-detail__climate-panel--open]="selectedCultivationId !== null"
      >
        @if (selectedCultivationId) {
          <app-plan-field-climate
            [fieldCultivationId]="selectedCultivationId"
            [planId]="planId"
            [planType]="selectedPlanType"
            [displayStartDate]="visibleRangeStartDate"
            [displayEndDate]="visibleRangeEndDate"
            (close)="closeClimatePanel()"
          />
        } @else {
          <p class="plan-detail__climate-placeholder">
            {{ 'plans.detail.select_cultivation_hint' | translate }}
          </p>
        }
      </div>
    </div>
  `
})
export class PlanGanttClimateShellComponent implements OnChanges {
  @Input({ required: true }) data!: CultivationPlanData;
  @Input() planType: CultivationPlanContextType = 'private';
  @Input() planId: number | null = null;
  @Input() deepLinkFieldCultivationId: number | null = null;
  @Input() learningOrchestrationAdjust = false;
  @Input() proposalOverlayBars: WeatherRescheduleGanttOverlayBar[] = [];
  @Output() adjustOrchestrationStarted = new EventEmitter<void>();
  @Output() planMutated = new EventEmitter<void>();

  selectedCultivationId: number | null = null;
  selectedPlanType: CultivationPlanContextType = this.planType;
  visibleRangeStartDate: string | null = null;
  visibleRangeEndDate: string | null = null;

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['deepLinkFieldCultivationId'] || changes['data']) {
      this.applyDeepLinkSelection();
    }
  }

  private applyDeepLinkSelection(): void {
    const resolved = resolveDeepLinkFieldCultivationId(
      this.data?.data?.cultivations ?? [],
      this.deepLinkFieldCultivationId
    );
    if (resolved == null) {
      return;
    }
    this.selectedCultivationId = resolved;
    this.selectedPlanType = this.planType;
  }

  handleCultivationSelection(event: CultivationSelectionEvent): void {
    const alreadySelected =
      this.selectedCultivationId === event.cultivationId &&
      this.selectedPlanType === event.planType;

    if (alreadySelected) {
      this.closeClimatePanel();
      return;
    }

    this.selectedCultivationId = event.cultivationId;
    this.selectedPlanType = event.planType;
  }

  closeClimatePanel(): void {
    this.selectedCultivationId = null;
    this.selectedPlanType = this.planType;
  }

  handleVisibleRangeUpdate(range: GanttVisibleRange): void {
    this.visibleRangeStartDate = this.toIsoDate(range.startDate);
    this.visibleRangeEndDate = this.toIsoDate(range.endDate);
  }

  private toIsoDate(value: Date): string {
    const year = value.getFullYear();
    const month = (value.getMonth() + 1).toString().padStart(2, '0');
    const day = value.getDate().toString().padStart(2, '0');
    return `${year}-${month}-${day}`;
  }
}
