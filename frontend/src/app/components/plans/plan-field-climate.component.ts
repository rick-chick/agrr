import {
  AfterViewChecked,
  AfterViewInit,
  ChangeDetectorRef,
  Component,
  ElementRef,
  EventEmitter,
  Input,
  OnChanges,
  OnDestroy,
  OnInit,
  Output,
  SimpleChanges,
  ViewChild
} from '@angular/core';
import { CommonModule } from '@angular/common';
import { RouterLink } from '@angular/router';
import Chart from 'chart.js/auto';
import type { ChartConfiguration, ChartDataset, Plugin } from 'chart.js';
import 'chartjs-adapter-date-fns';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { Subscription } from 'rxjs';
import {
  ClimateGddPoint,
  ClimateTemperaturePoint,
  StageRequirement
} from '../../domain/plans/field-cultivation-climate-data';
import { PlanFieldClimateView, PlanFieldClimateViewState } from './plan-field-climate.view';
import { LoadFieldClimateUseCase } from '../../usecase/plans/field-climate/load-field-climate.usecase';
import { LoadFieldClimateInputDto } from '../../usecase/plans/field-climate/load-field-climate.dtos';
import { CultivationPlanContextType } from '../../domain/plans/cultivation-plan-context-type';
import { PlanFieldClimatePresenter } from '../../adapters/plans/plan-field-climate.presenter';

const INITIAL_STATE: PlanFieldClimateViewState = {
  loading: false,
  error: null,
  climateData: null,
  workDayMarkers: [],
  latestImplementation: null
};

type StageTemperatureBand = {
  stageName: string;
  startValue: number;
  endValue: number;
  optimalMin: number;
  optimalMax: number;
  highThreshold?: number | null;
  lowThreshold?: number | null;
  optimalColor: string;
  stressColor: string;
};

@Component({
  selector: 'app-plan-field-climate',
  standalone: true,
  imports: [CommonModule, TranslateModule, RouterLink],
  template: `
    <section class="plan-field-climate">
      <header class="plan-field-climate__header">
        <div class="plan-field-climate__header-info">
          <p class="plan-field-climate__title">
            {{
              control.climateData?.field_cultivation?.crop_name ??
                ('plans.field_climate.header_title_fallback' | translate)
            }}
          </p>
          <p class="plan-field-climate__subtitle">
            {{
              control.climateData?.farm?.name ??
                ('plans.field_climate.header_subtitle_fallback' | translate)
            }}
          </p>
          <div class="plan-field-climate__header-meta">
            <span>{{
              control.climateData?.field_cultivation?.field_name ??
                ('plans.field_climate.period_unknown' | translate)
            }}</span>
            <span>{{ headerPeriod }}</span>
          </div>
          @if (control.latestImplementation) {
            <p class="plan-field-climate__latest-implementation">
              {{
                'plans.field_climate.latest_implementation_summary'
                  | translate
                    : {
                        name: control.latestImplementation.name,
                        deltaDays: control.latestImplementation.deltaDaysLabel ?? '—',
                        gddDelta: control.latestImplementation.gddDeltaLabel ?? '—'
                      }
              }}
            </p>
          }
          @if (planType === 'private' && planId && fieldCultivationId) {
            <a
              class="plan-field-climate__task-schedule-link"
              [routerLink]="['/plans', planId, 'task_schedule']"
              [queryParams]="{ field_cultivation_id: fieldCultivationId }"
            >
              {{ 'plans.field_climate.open_task_schedule' | translate }}
            </a>
          }
        </div>
        <button
          type="button"
          class="plan-field-climate__close"
          [attr.aria-label]="'plans.field_climate.close' | translate"
          (click)="close.emit()"
        >
          ×
        </button>
      </header>

      <div *ngIf="control.loading" class="plan-field-climate__status">
        <p>{{ 'plans.field_climate.loading' | translate }}</p>
      </div>

      <div *ngIf="control.error" class="plan-field-climate__error">
        <p>{{ control.error | translate }}</p>
        <button type="button" class="plan-field-climate__retry" (click)="retry()">
          {{ 'plans.field_climate.retry' | translate }}
        </button>
      </div>

      <section
        *ngIf="control.climateData"
        class="plan-field-climate__content plan-field-climate__content--chart-first"
      >
        <div class="plan-field-climate__metadata" id="plan-field-climate-metadata">
          <dl class="plan-field-climate__stats">
            <div>
              <dt>{{ 'plans.field_climate.base_temperature' | translate }}</dt>
              <dd>{{ control.climateData.crop_requirements.base_temperature }}℃</dd>
            </div>
            <div *ngIf="optimalRange">
              <dt>{{ 'plans.field_climate.optimal_range' | translate }}</dt>
              <dd>{{ optimalRange }}</dd>
            </div>
            <div>
              <dt>{{ 'plans.field_climate.current_stage' | translate }}</dt>
              <dd>{{ currentStage }}</dd>
            </div>
          </dl>

          <div class="plan-field-climate__stage-list">
            <article class="plan-field-climate__stage" *ngFor="let stage of stageRequirements">
              <p class="plan-field-climate__stage-name">{{ stage.name }}</p>
              <p class="plan-field-climate__stage-value">
                {{
                  'plans.field_climate.stage_gdd_value'
                    | translate: { value: stage.cumulative_gdd_required }
                }}
              </p>
            </article>
          </div>
        </div>

        <div class="plan-field-climate__charts-area">
          <a class="visually-hidden-focusable" href="#plan-field-climate-metadata">
            {{ 'plans.field_climate.a11y.skip_to_data_table' | translate }}
          </a>
          <div class="plan-field-climate__chart-tabs" role="tablist">
            <button
              type="button"
              role="tab"
              class="plan-field-climate__chart-tab"
              [class.plan-field-climate__chart-tab--active]="activeChartTab === 'temperature'"
              [attr.aria-selected]="activeChartTab === 'temperature'"
              (click)="selectChartTab('temperature')"
            >
              {{ 'plans.field_climate.daily_temperature' | translate }}
            </button>
            <button
              type="button"
              role="tab"
              class="plan-field-climate__chart-tab"
              [class.plan-field-climate__chart-tab--active]="activeChartTab === 'gdd'"
              [attr.aria-selected]="activeChartTab === 'gdd'"
              (click)="selectChartTab('gdd')"
            >
              {{ 'plans.field_climate.gdd_progress' | translate }}
            </button>
          </div>

          <div
            class="plan-field-climate__charts"
            [class.plan-field-climate__charts--tab-temperature]="activeChartTab === 'temperature'"
            [class.plan-field-climate__charts--tab-gdd]="activeChartTab === 'gdd'"
          >
            <article
              class="plan-field-climate__chart-card plan-field-climate__chart-card--temperature"
            >
              <header class="plan-field-climate__chart-card-heading">
                <h4>{{ 'plans.field_climate.daily_temperature' | translate }}</h4>
              </header>
              <div
                class="plan-field-climate__chart-wrapper"
                role="img"
                [attr.aria-label]="temperatureChartAriaLabel()"
              >
                <canvas #temperatureCanvas aria-hidden="true"></canvas>
              </div>
            </article>
            <article class="plan-field-climate__chart-card plan-field-climate__chart-card--gdd">
              <header class="plan-field-climate__chart-card-heading">
                <h4>{{ 'plans.field_climate.gdd_progress' | translate }}</h4>
              </header>
              <div
                class="plan-field-climate__chart-wrapper"
                role="img"
                [attr.aria-label]="gddChartAriaLabel()"
              >
                <canvas #gddCanvas aria-hidden="true"></canvas>
              </div>
            </article>
          </div>
        </div>
      </section>
    </section>
  `,
  styleUrls: ['./plan-field-climate.component.css']
})
export class PlanFieldClimateComponent
  implements
    PlanFieldClimateView,
    OnInit,
    OnChanges,
    AfterViewInit,
    AfterViewChecked,
    OnDestroy
{
  @Input() fieldCultivationId: number | null = null;
  @Input() planId: number | null = null;
  @Input() planType: CultivationPlanContextType = 'private';
  @Input() displayStartDate: string | null = null;
  @Input() displayEndDate: string | null = null;
  @Output() close = new EventEmitter<void>();

  @ViewChild('temperatureCanvas') temperatureCanvas?: ElementRef<HTMLCanvasElement>;
  @ViewChild('gddCanvas') gddCanvas?: ElementRef<HTMLCanvasElement>;

  activeChartTab: 'temperature' | 'gdd' = 'temperature';

  private _control: PlanFieldClimateViewState = { ...INITIAL_STATE };

  private temperatureChart: Chart | null = null;
  private gddChart: Chart | null = null;
  private currentRequest: LoadFieldClimateInputDto | null = null;
  private viewReady = false;
  private chartRefreshScheduled = false;
  private stageBands: StageTemperatureBand[] = [];
  private readonly stageColorPalette = [
    { optimal: 'rgba(59, 130, 246, 0.16)', stress: 'rgba(239, 68, 68, 0.08)' },
    { optimal: 'rgba(16, 185, 129, 0.16)', stress: 'rgba(239, 68, 68, 0.08)' },
    { optimal: 'rgba(249, 115, 22, 0.16)', stress: 'rgba(239, 68, 68, 0.08)' },
    { optimal: 'rgba(168, 85, 247, 0.16)', stress: 'rgba(239, 68, 68, 0.08)' },
    { optimal: 'rgba(14, 165, 233, 0.16)', stress: 'rgba(239, 68, 68, 0.08)' }
  ];
  private lastFieldCultivationId: number | null = null;
  private workDayMarkerTimestamps: number[] = [];
  private langChangeSub?: Subscription;

  constructor(
    private readonly presenter: PlanFieldClimatePresenter,
    private readonly useCase: LoadFieldClimateUseCase,
    private readonly cdr: ChangeDetectorRef,
    private readonly translate: TranslateService
  ) {}

  ngOnInit(): void {
    this.presenter.setView(this);
    this.langChangeSub = this.translate.onLangChange.subscribe(() => {
      if (this.temperatureChart || this.gddChart) {
        this.refreshCharts();
      }
      this.cdr.markForCheck();
    });
  }

  ngOnChanges(changes: SimpleChanges): void {
    if (
      changes['fieldCultivationId'] ||
      changes['planType'] ||
      changes['displayStartDate'] ||
      changes['displayEndDate']
    ) {
      this.loadClimateIfNeeded();
    }
  }

  ngAfterViewInit(): void {
    this.viewReady = true;
    this.scheduleChartRefresh();
  }

  ngAfterViewChecked(): void {
    if (!this.viewReady || !this.control.climateData) return;
    if ((!this.temperatureChart && this.temperatureCanvas) || (!this.gddChart && this.gddCanvas)) {
      this.scheduleChartRefresh();
    }
  }

  ngOnDestroy(): void {
    this.langChangeSub?.unsubscribe();
    this.temperatureChart?.destroy();
    this.gddChart?.destroy();
  }

  get control(): PlanFieldClimateViewState {
    return this._control;
  }

  set control(value: PlanFieldClimateViewState) {
    const newFieldId = value.climateData?.field_cultivation?.id ?? null;
    if (newFieldId !== this.lastFieldCultivationId) {
      this.resetChartsForNewField();
      this.lastFieldCultivationId = newFieldId;
    }
    this._control = value;
    this.workDayMarkerTimestamps = value.workDayMarkers
      .map((marker) => this.toTimestamp(marker.actualDate))
      .filter((timestamp): timestamp is number => timestamp != null);
    this.cdr.markForCheck();
    this.scheduleChartRefresh();
  }

  get headerPeriod(): string {
    const field = this.control.climateData?.field_cultivation;
    if (!field?.start_date || !field?.completion_date) {
      return this.translate.instant('plans.field_climate.period_unknown');
    }
    return `${field.start_date} – ${field.completion_date}`;
  }

  get stageRequirements() {
    return this.control.climateData?.stages ?? [];
  }

  get currentStage(): string {
    const gddPoints = this.control.climateData?.gdd_data;
    const lastPoint = gddPoints?.[gddPoints.length - 1];
    return (
      lastPoint?.current_stage ??
      this.translate.instant('plans.field_climate.period_unknown')
    );
  }

  get optimalRange(): string | null {
    const range = this.control.climateData?.crop_requirements.optimal_temperature_range;
    if (!range) return null;
    return `${range.min}℃ – ${range.max}℃`;
  }

  temperatureChartAriaLabel(): string {
    const climate = this.control.climateData;
    if (!climate) return '';
    return this.translate.instant('plans.field_climate.a11y.temperature_chart', {
      cropName: climate.field_cultivation.crop_name,
      fieldName: climate.field_cultivation.field_name,
      period: this.headerPeriod,
      baseTemp: climate.crop_requirements.base_temperature,
      currentStage: this.currentStage
    });
  }

  gddChartAriaLabel(): string {
    const climate = this.control.climateData;
    if (!climate) return '';
    return this.translate.instant('plans.field_climate.a11y.gdd_chart', {
      cropName: climate.field_cultivation.crop_name,
      fieldName: climate.field_cultivation.field_name,
      period: this.headerPeriod,
      currentStage: this.currentStage
    });
  }

  retry(): void {
    if (!this.currentRequest) return;
    this.control = {
      loading: true,
      error: null,
      climateData: null,
      workDayMarkers: [],
      latestImplementation: null
    };
    this.useCase.execute(this.currentRequest);
  }

  selectChartTab(tab: 'temperature' | 'gdd'): void {
    if (this.activeChartTab === tab) return;
    this.activeChartTab = tab;
    this.cdr.markForCheck();
    Promise.resolve().then(() => {
      const chart = tab === 'temperature' ? this.temperatureChart : this.gddChart;
      chart?.resize();
      this.scheduleChartRefresh();
    });
  }

  private chartLabel(key: string): string {
    return this.translate.instant(`plans.field_climate.chart.${key}`);
  }

  private loadClimateIfNeeded(): void {
    if (!this.fieldCultivationId) {
      this.currentRequest = null;
      this.control = {
        loading: false,
        error: null,
        climateData: null,
        workDayMarkers: [],
        latestImplementation: null
      };
      return;
    }

    const payload: LoadFieldClimateInputDto = {
      fieldCultivationId: this.fieldCultivationId,
      planType: this.planType,
      planId: this.planId,
      displayStartDate: this.displayStartDate,
      displayEndDate: this.displayEndDate
    };

    const shouldFetch =
      !this.currentRequest ||
      this.currentRequest.fieldCultivationId !== payload.fieldCultivationId ||
      this.currentRequest.planType !== payload.planType ||
      this.currentRequest.planId !== payload.planId ||
      this.currentRequest.displayStartDate !== payload.displayStartDate ||
      this.currentRequest.displayEndDate !== payload.displayEndDate;

    if (!shouldFetch) return;

    this.currentRequest = payload;
    this.control = {
      loading: true,
      error: null,
      climateData: null,
      workDayMarkers: [],
      latestImplementation: null
    };
    this.useCase.execute(payload);
  }

  private initializeCharts(): void {
    if (!this.viewReady) return;

    if (this.temperatureCanvas && !this.temperatureChart) {
      this.temperatureChart = new Chart(this.temperatureCanvas.nativeElement, {
        type: 'line',
        data: { labels: [], datasets: [] },
        options: this.buildChartOptions(this.chartLabel('temperature')),
        plugins: [this.getStageBandPlugin(), this.getWorkDayMarkerPlugin()]
      });
    }

    if (this.gddCanvas && !this.gddChart) {
      this.gddChart = new Chart(this.gddCanvas.nativeElement, {
        type: 'line',
        data: { labels: [], datasets: [] },
        options: this.buildGddChartOptions(this.chartLabel('cumulative_gdd')),
        plugins: [this.getWorkDayMarkerPlugin()]
      });
    }
  }

  private refreshCharts(): void {
    this.updateTemperatureChart();
    this.updateGddChart();
  }

  private scheduleChartRefresh(): void {
    if (this.chartRefreshScheduled) return;
    this.chartRefreshScheduled = true;

    Promise.resolve().then(() => {
      this.chartRefreshScheduled = false;
      this.initializeCharts();
      this.refreshCharts();
    });
  }

  private updateTemperatureChart(): void {
    if (!this.temperatureChart) return;
    const weather = this.control.climateData?.weather_data ?? [];
    if (weather.length === 0) {
      this.temperatureChart.data.labels = [];
      this.temperatureChart.data.datasets = [];
      this.temperatureChart.update();
      return;
    }

    this.stageBands = this.buildStageBands();

    const labels = weather.map(entry => entry.date);
    const datasets: ChartDataset<'line'>[] = [
      this.buildTemperatureDataset(this.chartLabel('min_temp'), weather, 'temperature_min', '#0ea5e9'),
      this.buildTemperatureDataset(this.chartLabel('mean_temp'), weather, 'temperature_mean', '#2563eb'),
      this.buildTemperatureDataset(this.chartLabel('max_temp'), weather, 'temperature_max', '#16a34a')
    ];

    this.temperatureChart.data.labels = labels;
    this.temperatureChart.data.datasets = datasets;
    this.temperatureChart.update();
  }

  private updateGddChart(): void {
    if (!this.gddChart) return;
    const gddData = this.control.climateData?.gdd_data ?? [];
    if (gddData.length === 0) {
      this.gddChart.data.labels = [];
      this.gddChart.data.datasets = [];
      this.gddChart.update();
      return;
    }

    const labels = gddData.map(entry => entry.date);
    const stageRequirementDataset = this.buildStageRequirementDataset(
      labels,
      gddData
    );

    const datasets: ChartDataset<'line'>[] = [
      this.buildGddDataset(
        this.chartLabel('daily_gdd'),
        gddData,
        entry => entry.gdd,
        '#f97316',
        'y2'
      ),
      this.buildGddDataset(
        this.chartLabel('cumulative_gdd'),
        gddData,
        entry => entry.cumulative_gdd,
        '#10b981',
        'y1'
      )
    ];

    if (stageRequirementDataset) {
      datasets.push(stageRequirementDataset);
    }

    this.gddChart.data.labels = labels;
    this.gddChart.data.datasets = datasets;
    this.gddChart.update();
  }

  private buildTemperatureDataset(
    label: string,
    data: ClimateTemperaturePoint[],
    key: 'temperature_min' | 'temperature_mean' | 'temperature_max',
    color: string
  ): ChartDataset<'line'> {
    return {
      label,
      data: data.map(entry => entry[key] ?? null),
      borderColor: color,
      backgroundColor: this.hexToRgba(color, 0.2),
      borderWidth: 2,
      tension: 0.3,
      pointRadius: 0,
      pointHoverRadius: 0,
      spanGaps: true,
      fill: false
    };
  }

  private buildGddDataset(
    label: string,
    data: ClimateGddPoint[],
    valueExtractor: (entry: ClimateGddPoint) => number,
    color: string,
    axisId: 'y1' | 'y2' = 'y1'
  ): ChartDataset<'line'> {
    return {
      label,
      data: data.map(entry => valueExtractor(entry)),
      borderColor: color,
      backgroundColor: this.hexToRgba(color, 0.15),
      borderWidth: 2,
      tension: 0.25,
      pointRadius: 0,
      pointHoverRadius: 0,
      spanGaps: true,
      fill: false,
      yAxisID: axisId
    };
  }

  private buildChartOptions(yLabel: string): ChartConfiguration<'line'>['options'] {
    return {
      responsive: true,
      maintainAspectRatio: false,
      layout: {
        padding: 8
      },
      plugins: {
        legend: {
          display: true,
          position: 'top'
        },
        tooltip: {
          mode: 'index',
          intersect: false
        }
      },
      elements: {
        point: {
          radius: 0,
          hoverRadius: 0
        }
      },
      scales: {
        x: {
          type: 'time',
          time: {
            unit: 'day',
            tooltipFormat: this.chartLabel('tooltip_format'),
            displayFormats: {
              day: this.chartDateTickFormat()
            }
          },
          grid: {
            color: '#e5e7eb'
          },
          ticks: {
            maxRotation: 0,
            autoSkip: true
          }
        },
        y: {
          title: {
            display: true,
            text: yLabel
          },
          grid: {
            color: '#e5e7eb'
          }
        }
      }
    };
  }

  private buildGddChartOptions(
    yLabel: string
  ): ChartConfiguration<'line'>['options'] {
    return {
      responsive: true,
      maintainAspectRatio: false,
      layout: {
        padding: 8
      },
      plugins: {
        legend: {
          display: true,
          position: 'top'
        },
        tooltip: {
          mode: 'index',
          intersect: false
        }
      },
      scales: {
        x: {
          type: 'time',
          time: {
            unit: 'day',
            tooltipFormat: this.chartLabel('tooltip_format'),
            displayFormats: {
              day: this.chartDateTickFormat()
            }
          },
          grid: {
            color: '#e5e7eb'
          },
          ticks: {
            maxRotation: 0,
            autoSkip: true
          }
        },
        y1: {
          type: 'linear',
          position: 'left',
          display: true,
          beginAtZero: true,
          min: 0,
          title: {
            display: true,
            text: yLabel,
            color: '#10b981'
          },
          ticks: {
            color: '#10b981'
          },
          grid: {
            color: '#e5e7eb'
          }
        },
        y2: {
          type: 'linear',
          position: 'right',
          display: true,
          beginAtZero: true,
          min: 0,
          title: {
            display: true,
            text: this.chartLabel('daily_gdd'),
            color: '#f97316'
          },
          ticks: {
            color: '#f97316'
          },
          grid: {
            drawOnChartArea: false
          }
        }
      }
    };
  }

  private chartDateTickFormat(): string {
    switch (this.translate.currentLang) {
      case 'in':
        return 'dd/MM';
      case 'ja':
        return 'MM/dd';
      default:
        return 'MM/dd';
    }
  }

  private buildStageBands(): StageTemperatureBand[] {
    const climate = this.control.climateData;
    if (!climate) return [];
    const gddData = climate.gdd_data;
    if (!gddData.length) return [];
    if (!climate.stages || climate.stages.length === 0) return [];

    const palette = this.stageColorPalette;
    const fallbackStart =
      this.toTimestamp(climate.field_cultivation.start_date) ??
      this.toTimestamp(gddData[0]?.date) ??
      Date.now();
    const fallbackEnd =
      this.toTimestamp(climate.field_cultivation.completion_date) ??
      this.toTimestamp(gddData[gddData.length - 1]?.date) ??
      Date.now();

    const bands: StageTemperatureBand[] = [];
    for (let index = 0; index < climate.stages.length; index++) {
      const stage = climate.stages[index];
      const prevCumulative =
        index > 0 ? climate.stages[index - 1].cumulative_gdd_required : 0;
      const isLastStage = index === climate.stages.length - 1;

      const stageRecords = gddData.filter((entry) => {
        if (isLastStage) {
          return entry.cumulative_gdd > prevCumulative;
        }
        return (
          entry.cumulative_gdd >= prevCumulative &&
          entry.cumulative_gdd <= stage.cumulative_gdd_required
        );
      });

      const recordsToUse = stageRecords.length ? stageRecords : gddData;
      const startValue =
        recordsToUse.length > 0
          ? this.toTimestamp(recordsToUse[0].date) ?? fallbackStart
          : fallbackStart;
      const endValue =
        recordsToUse.length > 0
          ? this.toTimestamp(recordsToUse[recordsToUse.length - 1].date) ?? fallbackEnd
          : fallbackEnd;

      const color = palette[index % palette.length];
      const optimalMin =
        stage.optimal_temperature_min ??
        climate.crop_requirements.optimal_temperature_range?.min ??
        climate.crop_requirements.base_temperature;
      const optimalMax =
        stage.optimal_temperature_max ??
        climate.crop_requirements.optimal_temperature_range?.max ??
        climate.crop_requirements.base_temperature;

      bands.push({
        stageName: stage.name,
        startValue: startValue || fallbackStart,
        endValue: endValue || fallbackEnd,
        optimalMin,
        optimalMax,
        highThreshold: stage.high_stress_threshold,
        lowThreshold: stage.low_stress_threshold,
        optimalColor: color.optimal,
        stressColor: color.stress
      });
    }

    return bands;
  }

  private getWorkDayMarkerPlugin(): Plugin<'line'> {
    return {
      id: 'workDayMarkerPlugin',
      beforeDatasetsDraw: (chart) => {
        if (!this.workDayMarkerTimestamps.length) return;
        const ctx = chart.ctx;
        const xScale = chart.scales['x'];
        const yScale = chart.scales['y'] ?? chart.scales['y1'];
        if (!xScale || !yScale) return;

        ctx.save();
        ctx.strokeStyle = 'rgba(234, 88, 12, 0.8)';
        ctx.lineWidth = 1.5;
        ctx.setLineDash([4, 3]);
        for (const timestamp of this.workDayMarkerTimestamps) {
          const x = xScale.getPixelForValue(timestamp);
          if (isNaN(x)) continue;
          ctx.beginPath();
          ctx.moveTo(x, yScale.top);
          ctx.lineTo(x, yScale.bottom);
          ctx.stroke();
        }
        ctx.setLineDash([]);
        ctx.restore();
      }
    };
  }

  private getStageBandPlugin(): Plugin<'line'> {
    return {
      id: 'stageBandPlugin',
      beforeDatasetsDraw: (chart) => {
        if (!this.stageBands.length) return;
        const ctx = chart.ctx;
        const xScale = chart.scales['x'];
        const yScale = chart.scales['y'];
        if (!xScale || !yScale) return;

        ctx.save();
        this.stageBands.forEach(band => {
          const startX = xScale.getPixelForValue(band.startValue);
          const endX = xScale.getPixelForValue(band.endValue);
          if (isNaN(startX) || isNaN(endX) || endX <= startX) return;

          const top = yScale.getPixelForValue(band.optimalMax);
          const bottom = yScale.getPixelForValue(band.optimalMin);
          if (isNaN(top) || isNaN(bottom)) return;
          const height = bottom - top;
          if (height <= 0) return;

          ctx.fillStyle = band.optimalColor;
          ctx.fillRect(startX, top, endX - startX, height);

          ctx.lineWidth = 1.5;
          ctx.strokeStyle = band.stressColor;
          ctx.setLineDash([5, 4]);
          if (band.highThreshold !== undefined && band.highThreshold !== null) {
            const highY = yScale.getPixelForValue(band.highThreshold);
            if (!isNaN(highY)) {
              ctx.beginPath();
              ctx.moveTo(startX, highY);
              ctx.lineTo(endX, highY);
              ctx.stroke();
            }
          }
          if (band.lowThreshold !== undefined && band.lowThreshold !== null) {
            const lowY = yScale.getPixelForValue(band.lowThreshold);
            if (!isNaN(lowY)) {
              ctx.beginPath();
              ctx.moveTo(startX, lowY);
              ctx.lineTo(endX, lowY);
              ctx.stroke();
            }
          }

          ctx.setLineDash([]);
          ctx.font = '12px sans-serif';
          ctx.fillStyle = 'rgba(255,255,255,0.95)';
          ctx.fillText(
            band.stageName,
            startX + 6,
            Math.min(top + 16, top + height - 8)
          );
        });
        ctx.restore();
      }
    };
  }

  private resetChartsForNewField(): void {
    this.stageBands = [];
    this.temperatureChart?.destroy();
    this.gddChart?.destroy();
    this.temperatureChart = null;
    this.gddChart = null;
  }

  private toTimestamp(value?: string | null): number | null {
    if (!value) return null;
    const parsed = Date.parse(value);
    return Number.isNaN(parsed) ? null : parsed;
  }

  private buildStageRequirementDataset(
    labels: string[],
    gddData: ClimateGddPoint[]
  ): ChartDataset<'line'> | null {
    const stages = this.stageRequirements;
    if (stages.length === 0 || gddData.length === 0) {
      return null;
    }

    const data = gddData.map((entry) => {
      const cumulative = entry.cumulative_gdd ?? 0;
      return this.getStageRequirementForCumulative(cumulative, stages);
    });

    return {
      label: this.chartLabel('required_cumulative_gdd'),
      data,
      stepped: 'before',
      borderColor: '#ef4444',
      backgroundColor: 'transparent',
      borderWidth: 1.5,
      borderDash: [6, 4],
      pointRadius: 0,
      pointHoverRadius: 0,
      spanGaps: true,
      fill: false,
      yAxisID: 'y1'
    };
  }

  private getStageRequirementForCumulative(
    cumulative: number,
    stages: StageRequirement[]
  ): number {
    for (const stage of stages) {
      if (cumulative <= stage.cumulative_gdd_required) {
        return stage.cumulative_gdd_required;
      }
    }

    return stages.at(-1)?.cumulative_gdd_required ?? 0;
  }

  private hexToRgba(hex: string, alpha: number): string {
    const stripped = hex.replace('#', '');
    const bigint = parseInt(stripped, 16);
    const r = (bigint >> 16) & 255;
    const g = (bigint >> 8) & 255;
    const b = bigint & 255;
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }
}
