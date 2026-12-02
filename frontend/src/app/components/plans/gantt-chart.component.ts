import {
  Component,
  EventEmitter,
  Input,
  OnChanges,
  OnInit,
  Output,
  SimpleChanges,
  ElementRef,
  ViewChild,
  AfterViewInit,
  OnDestroy,
  inject,
  ChangeDetectorRef,
  PLATFORM_ID
} from '@angular/core';
import { CommonModule, isPlatformBrowser } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { CultivationPlanData, CultivationData, AvailableCropData } from '../../domain/plans/cultivation-plan-data';
import type { WeatherRescheduleGanttOverlayBar } from '../../domain/plans/weather-reschedule-proposal-preview';
import { CultivationPlanContextType } from '../../domain/plans/cultivation-plan-context-type';
import {
  addMonths,
  buildGanttFieldGroups,
  buildGanttTimeAxisSegments,
  buildGanttVisibleRangeFromStart,
  clampGanttChartWidth,
  computeGanttBarLabelPosition,
  resolveGanttBarLabelPresentation,
  resolveGanttYearLabelPlacement,
  computeGanttBarParamsForPlanView,
  computeGanttChartHeight,
  determineGanttTimeScale,
  GanttFieldGroup,
  GanttTimeAxisSegment,
  GanttTimeScale,
  GanttTimeUnit,
  ganttCropFillColor,
  ganttCropStrokeColor,
  applyGanttCultivationMove,
  normalizePlanBounds,
  formatGanttFieldRowIndexLabel,
  getGanttFieldLabelCenterX,
  getGanttFieldLabelAnchorX,
  getGanttFieldDividerX,
  getGanttFieldLabelClipWidth,
  getGanttMarginLeft,
  resolveGanttDragCommit,
  pickGanttActiveTouchIndex,
  collectTouchIdentifiers,
  computeGanttPointerDragDistancePx,
  shouldShowGanttTrashDropzone,
  resolveGanttMobileDragFieldContext,
  computeGanttDragPointerSvgOffset,
  computeGanttDragBarSvgPosition,
  resolveGanttEffectiveDisplayRange,
  buildGanttDragDropLayout,
  shouldActivateGanttDrag,
  shouldIgnoreGanttPointerCancel,
  shouldReinitializeGanttVisibleRange,
  DEFAULT_GANTT_CHART_DIMENSIONS,
  GanttChartDimensions,
  GanttVisibleRange,
  parseGanttPlanBounds,
  buildGanttAddCropDisplayRange,
  isPointInsideClientRect
} from '../../domain/plans/gantt-chart-layout';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { GANTT_I18N_KEYS } from '../../core/i18n/gantt-locale.keys';
import { GanttAddCropRequest } from '../../usecase/plans/gantt-plan-mutation.dtos';
import { GanttChartView, GanttChartViewControl } from './gantt-chart.view';
import { GanttMobileActionsMenuComponent } from './gantt-mobile-actions-menu.component';
import { FlashMessageService } from '../../services/flash-message.service';
import { applyPendingErrorFlashViewEffects } from '../../core/view-effects/pending-error-flash-view.effects';
import { GanttChartPresenter } from '../../usecase/plans/gantt-chart.providers';
import { LoadGanttPlanDataUseCase } from '../../usecase/plans/load-gantt-plan-data.usecase';
import { RunGanttPlanMutationUseCase } from '../../usecase/plans/run-gantt-plan-mutation.usecase';

type GanttPendingDeleteAction =
  | { type: 'cultivation'; cultivation: CultivationData }
  | { type: 'field'; group: GanttFieldGroup };

@Component({
  selector: 'app-gantt-chart',
  standalone: true,
  imports: [CommonModule, TranslateModule, FormsModule, RouterLink, GanttMobileActionsMenuComponent],
  template: `
    @if (showOptimizationLock) {
      <div class="screen-lock-overlay" aria-live="polite">
        <div class="screen-lock-content">
          <div class="spinner"></div>
          <p>{{ 'plans.gantt.optimizing' | translate }}</p>
        </div>
      </div>
    }
    @if (planMutationStaleLocked) {
      <div class="gantt-stale-lock-banner" role="alert" aria-live="assertive">
        <p>{{ 'plans.gantt.stale_lock.message' | translate }}</p>
        <button
          type="button"
          class="btn btn-secondary gantt-stale-lock-banner__refresh"
          (click)="reloadPlanDataFromStaleLock()">
          {{ 'plans.gantt.stale_lock.refresh' | translate }}
        </button>
      </div>
    }
    <div class="gantt-page" [class.gantt-page--touch-drag]="isMobileLayout && draggedCultivation">
      <div class="gantt-action-bar">
        <div class="gantt-action-bar__leading">
          <ng-content select="[ganttActionPrefix]" />
          @if (isMobileLayout) {
          <div class="gantt-action-bar__primary-actions">
            <button
              class="action-button action-button--icon action-button--secondary gantt-action-bar__crop-primary"
              type="button"
              (click)="mobileActionsMenu.closeMenu(); toggleCropPalette()"
              [class.active]="isCropPaletteOpen"
              [attr.aria-label]="
                (isCropPaletteOpen ? 'js.gantt.crop_palette_cancel' : 'js.gantt.add_crop_button') | translate
              ">
              @if (!isCropPaletteOpen) {
                <svg class="action-button__icon" viewBox="0 0 24 24" aria-hidden="true">
                  <path fill="currentColor" d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z" />
                </svg>
              } @else {
                <svg class="action-button__icon" viewBox="0 0 24 24" aria-hidden="true">
                  <path
                    fill="currentColor"
                    d="M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z" />
                </svg>
              }
            </button>
            <app-gantt-mobile-actions-menu
              #mobileActionsMenu
              [fieldFormVisible]="fieldFormVisible"
              [fieldLegendOpen]="fieldLegendOpen"
              (addFieldToggle)="toggleFieldForm()"
              (fieldLegendToggle)="toggleFieldLegend()"
            />
          </div>
          } @else {
          <button
            class="action-button action-button--secondary"
            type="button"
            (click)="toggleCropPalette()"
            [class.active]="isCropPaletteOpen">
            @if (!isCropPaletteOpen) {
              <span>{{ 'js.gantt.add_crop_button' | translate }}</span>
            } @else {
              <span>{{ 'js.gantt.crop_palette_cancel' | translate }}</span>
            }
          </button>
          <button
            class="action-button action-button--secondary"
            type="button"
            (click)="toggleFieldForm()"
            [class.active]="fieldFormVisible">
            @if (!fieldFormVisible) {
              <span>{{ 'js.gantt.add_field_button' | translate }}</span>
            } @else {
              <span>{{ 'js.gantt.crop_palette_cancel' | translate }}</span>
            }
          </button>
          }
        </div>
        <div class="gantt-range-controls">
          <button
            class="range-button"
            [class.range-button--icon]="isMobileLayout"
            type="button"
            (click)="shiftVisibleRange(-1)"
            [attr.aria-label]="isMobileLayout ? ('plans.gantt.range.prev_month' | translate) : null">
            @if (isMobileLayout) {
              <svg class="range-button__icon" viewBox="0 0 24 24" aria-hidden="true">
                <path
                  fill="currentColor"
                  d="M15.41 7.41 14 6l-6 6 6 6 1.41-1.41L10.83 12z" />
              </svg>
            } @else {
              {{ 'plans.gantt.range.prev_month' | translate }}
            }
          </button>
          <div class="gantt-range-label">
            <strong class="gantt-range-label__value">{{ visibleRangeLabel || '—' }}</strong>
          </div>
          <button
            class="range-button"
            [class.range-button--icon]="isMobileLayout"
            type="button"
            (click)="shiftVisibleRange(1)"
            [attr.aria-label]="isMobileLayout ? ('plans.gantt.range.next_month' | translate) : null">
            @if (isMobileLayout) {
              <svg class="range-button__icon" viewBox="0 0 24 24" aria-hidden="true">
                <path
                  fill="currentColor"
                  d="M8.59 16.59 13.17 12 8.59 7.41 10 6l6 6-6 6-1.41-1.41z" />
              </svg>
            } @else {
              {{ 'plans.gantt.range.next_month' | translate }}
            }
          </button>
        </div>
      </div>

      @if (isCropPaletteOpen) {
        <div class="crop-palette">
          <p class="section-title">{{ 'js.gantt.crop_palette_title' | translate }}</p>
          @if (data?.data?.available_crops && data!.data.available_crops!.length > 0) {
            <div class="crop-list">
              @for (crop of data!.data.available_crops!; track crop.id) {
                <button
                  class="crop-card"
                  type="button"
                  [class.selected]="selectedCrop?.id === crop.id"
                  (click)="selectCrop(crop)">
                  <span class="crop-name">{{ crop.name }}</span>
                  <span class="crop-variety">{{ crop.variety }}</span>
                </button>
              }
            </div>
          } @else {
            <div class="crop-palette__empty">
              <p class="empty-state">{{ 'js.gantt.crop_palette_no_crops' | translate }}</p>
              <a routerLink="/crops/new" class="btn btn-secondary crop-palette__register-crop">
                {{ 'plans.gantt.empty_state.register_crop' | translate }}
              </a>
            </div>
          }


        </div>
      }

      @if (fieldFormVisible) {
        <div class="field-form">
          <div class="field-form-row">
            <label>{{ 'js.gantt.field_form_name_label' | translate }}</label>
            <input
              type="text"
              [(ngModel)]="newFieldName"
              name="newFieldName"
              [placeholder]="'js.gantt.field_form_name_placeholder' | translate" />
          </div>
          <div class="field-form-row">
            <label>{{ 'js.gantt.field_form_area_label' | translate }}</label>
            <input
              type="number"
              [(ngModel)]="newFieldArea"
              name="newFieldArea"
              min="0"
              step="1"
              [placeholder]="'js.gantt.field_form_area_placeholder' | translate" />
          </div>
          <button
            class="action-button"
            type="button"
            (click)="confirmAddField()"
            [disabled]="isFieldFormLoading || !newFieldName || !newFieldArea">
            @if (!isFieldFormLoading) {
              <span>{{ 'js.gantt.field_form_submit' | translate }}</span>
            } @else {
              <span>{{ 'js.gantt.adding_field_loading' | translate }}</span>
            }
          </button>
        </div>
      }

      @if (isMobileLayout && fieldLegendOpen) {
        <div class="gantt-field-legend">
          <p class="section-title">{{ 'plans.gantt.mobile.field_legend_title' | translate }}</p>
          <ul class="gantt-field-legend__list">
            @for (group of fieldGroups; track group.fieldId; let i = $index) {
              <li class="gantt-field-legend__item">
                <span class="gantt-field-legend__label">
                  {{ 'plans.gantt.mobile.field_legend_item' | translate: { index: formatGanttFieldRowIndexLabel(i), fieldName: group.fieldName } }}
                </span>
                @if (group.cultivations.length === 0) {
                  <button
                    class="gantt-field-legend__delete"
                    type="button"
                    (click)="confirmRemoveField(group)">
                    {{ 'plans.gantt.mobile.field_legend_delete' | translate }}
                  </button>
                }
              </li>
            }
          </ul>
        </div>
      }

      <div class="gantt-container" #container>
        @if (!data || !data.data || !data.data.fields || data.data.fields.length === 0 || !data.data.cultivations) {
          <div class="no-data-message">
            @if (!data) {
              <div class="no-data-message__content">
                <p>{{ 'plans.gantt.no_plan_data' | translate }}</p>
                @if (planId) {
                  <button
                    type="button"
                    class="btn btn-secondary no-data-message__reload"
                    (click)="reloadPlanData()">
                    {{ 'plans.gantt.empty_state.reload' | translate }}
                  </button>
                }
              </div>
            } @else if (!data.data.fields || data.data.fields.length === 0) {
              <div class="no-data-message__content">
                <p>{{ 'plans.gantt.no_field_data' | translate }}</p>
                <button
                  type="button"
                  class="btn btn-primary no-data-message__add-field"
                  (click)="toggleFieldForm()">
                  {{ 'plans.gantt.empty_state.add_field' | translate }}
                </button>
              </div>
            } @else {
              <p>{{ 'plans.gantt.no_data' | translate }}</p>
            }
          </div>
        } @else {
          @if (isMobileLayout && dragFieldContext) {
            <div class="gantt-drag-context" aria-live="polite">
              {{
                'plans.gantt.mobile.drag_target_field'
                  | translate: { index: dragFieldContext.rowIndex, fieldName: dragFieldContext.fieldName }
              }}
            </div>
          }
          <div class="gantt-scroll-area">
            <svg
              #svg
              class="custom-gantt-chart"
              role="img"
              [attr.aria-label]="ganttChartSummaryAriaLabel()"
              [attr.width]="config.width"
              [attr.height]="config.height">
            <defs>
              <linearGradient id="bgGradient" x1="0%" y1="0%" x2="0%" y2="100%">
                <stop offset="0%" style="stop-color:#ffffff;stop-opacity:1" />
                <stop offset="100%" style="stop-color:#f9fafb;stop-opacity:1" />
              </linearGradient>
            </defs>
            
            <!-- Background -->
            <rect [attr.width]="config.width" [attr.height]="config.height" fill="url(#bgGradient)" class="gantt-background" />
            
            <!-- Field Row Highlight (for drag feedback) -->
            <rect #highlightRect class="field-row-highlight" 
                  [attr.width]="config.width" 
                  fill="#FFEB3B" 
                  opacity="0" 
                  style="pointer-events: none;" />

            <!-- Timeline Header -->
            <g class="timeline-header">
              <text
                [attr.x]="getGanttFieldLabelCenterX(config.margin.left)"
                y="30"
                class="header-label"
                text-anchor="middle"
                font-size="14"
                font-weight="bold"
                fill="#374151">
                @if (isMobileLayout) {
                  {{ 'plans.gantt.mobile.field_column_short' | translate }}
                } @else {
                  {{ 'shared.navbar.farms' | translate }}
                }
              </text>
              @for (month of months; track month.date.getTime(); let isLast = $last) {
                @if (month.showLabel) {
                  <text [attr.x]="month.x + (month.width / 2)" y="30" class="month-label" text-anchor="middle" font-size="12" font-weight="600" fill="#1F2937">
                    {{ month.label }}
                  </text>
                }
                @if (month.showYear) {
                  @if (yearLabelPlacement(month, isLast); as yearLabel) {
                    <text
                      [attr.x]="yearLabel.x"
                      y="15"
                      class="year-label"
                      [attr.text-anchor]="yearLabel.textAnchor"
                      font-size="11"
                      font-weight="bold"
                      fill="#6B7280">
                      {{ month.year }}{{ 'plans.gantt.labels.year' | translate }}
                    </text>
                  }
                }
                <line [attr.x1]="month.x" y1="40" [attr.x2]="month.x" [attr.y2]="config.height" stroke="#E5E7EB" stroke-width="1" />
              }
            </g>

            <!-- Field Rows -->
            @for (group of fieldGroups; track group.fieldId; let i = $index) {
              <g
                class="field-row"
                role="group"
                [attr.aria-label]="fieldRowAriaLabel(group, i)"
                [attr.transform]="'translate(0, ' + (config.margin.top + i * config.rowHeight) + ')'">
                @if (!isMobileLayout) {
                  <clipPath [attr.id]="'field-label-clip-' + i">
                    <rect
                      x="0"
                      y="0"
                      [attr.width]="getGanttFieldLabelClipWidth(config.margin.left)"
                      [attr.height]="config.rowHeight" />
                  </clipPath>
                }
                <text
                  [attr.x]="isMobileLayout ? getGanttFieldLabelCenterX(config.margin.left) : getGanttFieldLabelAnchorX(config.margin.left)"
                  [attr.y]="config.rowHeight / 2 + 5"
                  class="field-label"
                  [attr.text-anchor]="isMobileLayout ? 'middle' : 'end'"
                  [attr.clip-path]="!isMobileLayout ? 'url(#field-label-clip-' + i + ')' : null"
                  font-size="14"
                  font-weight="600"
                  fill="#374151">
                  @if (!isMobileLayout) {
                    <title>{{ group.fieldName }}</title>
                  }
                  @if (isMobileLayout) {
                    {{ formatGanttFieldRowIndexLabel(i) }}
                  } @else {
                    {{ group.fieldName }}
                  }
                </text>
                <line
                  [attr.x1]="getGanttFieldDividerX(config.margin.left)"
                  y1="0"
                  [attr.x2]="getGanttFieldDividerX(config.margin.left)"
                  [attr.y2]="config.rowHeight"
                  stroke="#D1D5DB"
                  stroke-width="2" />
                @if (group.cultivations.length === 0 && !isMobileLayout) {
                  <text
                    class="field-delete-icon"
                    x="12"
                    [attr.y]="config.rowHeight / 2 + 5"
                    text-anchor="middle"
                    font-size="14"
                    fill="#ef4444"
                    (click)="confirmRemoveField(group); $event.stopPropagation()">
                    ×
                  </text>
                }
                
                <!-- Cultivation Bars -->
                @for (cultivation of group.cultivations; track cultivation.id) {
                  @if (getBarParams(cultivation); as params) {
                    <g class="cultivation-bar" 
                       role="button"
                       [attr.aria-label]="cultivationBarAriaLabel(cultivation)"
                       [attr.aria-selected]="cultivationAriaSelected(cultivation.id)"
                       (pointerdown)="onPointerDown($event, cultivation)"
                       [class.dragging]="draggedCultivation?.id === cultivation.id"
                       [attr.data-id]="cultivation.id"
                       [attr.data-field]="cultivation.field_name">
                      <rect [attr.x]="params.x" 
                            [attr.y]="config.barPadding" 
                            [attr.width]="params.width" 
                            [attr.height]="config.barHeight" 
                            rx="6" ry="6"
                            [attr.fill]="ganttCropFillColor(cultivation.crop_name)"
                            [attr.stroke]="ganttCropStrokeColor(cultivation.crop_name)"
                            stroke-width="2.5"
                            class="bar-bg"
                            style="cursor: grab;" />
                      @if (barLabelPresentation(params.x, params.width); as barLabel) {
                        <defs>
                          <clipPath [attr.id]="'bar-label-clip-' + cultivation.id">
                            <rect
                              [attr.x]="barLabel.clipX"
                              [attr.y]="config.barPadding"
                              [attr.width]="barLabel.clipWidth"
                              [attr.height]="config.barHeight" />
                          </clipPath>
                        </defs>
                        <text
                              [attr.x]="barLabel.x"
                              [attr.y]="config.barPadding + config.barHeight / 2 + 5"
                              class="bar-label"
                              [attr.text-anchor]="barLabel.textAnchor"
                              [attr.clip-path]="'url(#bar-label-clip-' + cultivation.id + ')'"
                              font-size="12"
                              font-weight="600"
                              fill="#1F2937"
                              style="pointer-events: none;">
                          <title>{{ cultivation.crop_name }}</title>
                          {{ cultivation.crop_name }}
                        </text>
                      }
                    </g>
                  }
                }
                @for (overlayBar of overlayBarsForGroup(group); track overlayBar.cultivationId) {
                  @if (getOverlayBarParams(overlayBar); as overlayParams) {
                    <g
                      class="cultivation-bar cultivation-bar--proposal-overlay"
                      [attr.data-id]="overlayBar.cultivationId"
                      [attr.aria-hidden]="true"
                    >
                      <rect
                        [attr.x]="overlayParams.x"
                        [attr.y]="config.barPadding"
                        [attr.width]="overlayParams.width"
                        [attr.height]="config.barHeight"
                        rx="6"
                        ry="6"
                        [attr.fill]="ganttCropFillColor(overlayBar.cropName)"
                        [attr.stroke]="ganttCropStrokeColor(overlayBar.cropName)"
                        stroke-width="2.5"
                        stroke-dasharray="5,5"
                        fill-opacity="0.25"
                        pointer-events="none"
                      />
                    </g>
                  }
                }
              </g>
            }
            </svg>
          </div>
        }
      </div>

      @if (showTrashDropzone) {
        <div
          #trashDropzone
          class="gantt-trash-dropzone"
          [class.gantt-trash-dropzone--active]="trashDropzoneActive"
          [attr.aria-label]="'plans.gantt.trash_drop_label' | translate"
          role="button"
        >
          <svg class="gantt-trash-dropzone__icon" viewBox="0 0 24 24" aria-hidden="true">
            <path
              fill="currentColor"
              d="M9 3h6l1 2h4v2H4V5h4l1-2zm1 6h2v9h-2V9zm4 0h2v9h-2V9zM7 9h2v9H7V9zm-1 11h12a2 2 0 0 0 2-2V9H6v9a2 2 0 0 0 2 2z" />
          </svg>
        </div>
      }
    </div>

    <dialog
      #deleteConfirmDialog
      class="confirm-dialog gantt-chart__delete-confirm"
      [attr.aria-labelledby]="'gantt-delete-confirm-title'"
      [attr.aria-describedby]="'gantt-delete-confirm-message'"
      (cancel)="cancelDeleteConfirmDialog($event)"
      (click)="onDeleteConfirmDialogBackdropClick($event)"
    >
      @if (pendingDeleteAction) {
        <h2 id="gantt-delete-confirm-title" class="confirm-dialog__title">
          {{ 'common.delete' | translate }}
        </h2>
        <p id="gantt-delete-confirm-message" class="confirm-dialog__message">
          {{ deleteConfirmMessage }}
        </p>
        <div class="confirm-dialog__actions">
          <button type="button" class="btn btn-secondary" (click)="cancelDeleteConfirmDialog()">
            {{ 'common.cancel' | translate }}
          </button>
          <button type="button" class="btn btn-danger" (click)="confirmDeleteAction()">
            {{ 'common.delete' | translate }}
          </button>
        </div>
      }
    </dialog>
  `,
  styleUrls: ['./gantt-chart.component.css']
})
export class GanttChartComponent
  implements OnInit, OnChanges, AfterViewInit, OnDestroy, GanttChartView
{
  readonly formatGanttFieldRowIndexLabel = formatGanttFieldRowIndexLabel;
  readonly getGanttFieldLabelCenterX = getGanttFieldLabelCenterX;
  readonly getGanttFieldLabelAnchorX = getGanttFieldLabelAnchorX;
  readonly getGanttFieldDividerX = getGanttFieldDividerX;
  readonly getGanttFieldLabelClipWidth = getGanttFieldLabelClipWidth;
  readonly ganttCropFillColor = ganttCropFillColor;
  readonly ganttCropStrokeColor = ganttCropStrokeColor;
  @Input() data: CultivationPlanData | null = null;
  @Input() planType: CultivationPlanContextType = 'private';
  @Input() planId: number | null = null;
  @Input() selectedCultivationId: number | null = null;
  @Input() learningOrchestrationAdjust = false;
  @Input() proposalOverlayBars: WeatherRescheduleGanttOverlayBar[] = [];
  @Output() cultivationSelected = new EventEmitter<{
    cultivationId: number;
    planType: CultivationPlanContextType;
  }>();
  @Output() visibleRangeChange = new EventEmitter<GanttVisibleRange>();
  @Output() adjustOrchestrationStarted = new EventEmitter<void>();
  @Output() planMutated = new EventEmitter<void>();

  @ViewChild('container') container!: ElementRef<HTMLDivElement>;
  @ViewChild('svg') svgElement!: ElementRef<SVGSVGElement>;
  @ViewChild('highlightRect') highlightRect!: ElementRef<SVGRectElement>;
  @ViewChild('trashDropzone') trashDropzone?: ElementRef<HTMLElement>;
  @ViewChild('deleteConfirmDialog') deleteConfirmDialogRef?: ElementRef<HTMLDialogElement>;

  pendingDeleteAction: GanttPendingDeleteAction | null = null;

  /** max-width: 768px — matches project mobile breakpoints */
  isMobileLayout = false;
  fieldLegendOpen = false;
  dragFieldContext: { rowIndex: number; fieldName: string } | null = null;
  showTrashDropzone = false;
  trashDropzoneActive = false;

  config: GanttChartDimensions = { ...DEFAULT_GANTT_CHART_DIMENSIONS };

  fieldGroups: GanttFieldGroup[] = [];
  months: GanttTimeAxisSegment[] = [];
  timeScale: GanttTimeScale = { unit: GanttTimeUnit.Month, interval: 1 };
  isCropPaletteOpen = false;
  selectedCrop: AvailableCropData | null = null;

  fieldFormVisible = false;
  newFieldName = '';
  newFieldArea: number | null = null;
  isFieldFormLoading = false;

  visibleStartDate: Date | null = null;
  visibleEndDate: Date | null = null;
  visibleRangeLabel = '';

  private lastPlanStartTime = 0;
  private lastPlanEndTime = 0;
  
  private isDragging = false;
  draggedCultivation: CultivationData | null = null;
  private dragStartX = 0;
  private dragStartY = 0;
  private pointerDragDistance = 0;
  private activePointerId: number | null = null;
  private mobileMediaQuery: MediaQueryList | null = null;
  private readonly onMobileLayoutChange = () => {
    this.isMobileLayout = this.mobileMediaQuery?.matches ?? false;
    if (!this.isMobileLayout) {
      this.fieldLegendOpen = false;
      this.dragFieldContext = null;
    }
    this.applyLayoutMargins();
    this.updateDimensions();
    this.scheduleDetectChanges();
  };
  private originalBarX = 0;
  private originalBarY = 0;
  private dragStartDisplayStartDate: Date | null = null;
  private dragStartDisplayEndDate: Date | null = null;
  private originalFieldIndex = -1;
  private cachedBarBg: SVGRectElement | null = null;
  private cachedLabel: SVGTextElement | null = null;
  private cachedClipRect: SVGRectElement | null = null;
  private barWidth = 0;
  private barHeight = 0;
  private initialMouseSvgOffset = { x: 0, y: 0 };
  private lastTargetFieldIndex = -1;
  private globalPointerMoveHandler: ((event: PointerEvent) => void) | null = null;
  private globalPointerUpHandler: ((event: PointerEvent) => void) | null = null;
  private globalPointerCancelHandler: ((event: PointerEvent) => void) | null = null;
  private globalTouchEndHandler: ((event: TouchEvent) => void) | null = null;
  private globalTouchMoveHandler: ((event: TouchEvent) => void) | null = null;
  private svgTouchStartHandler: ((event: TouchEvent) => void) | null = null;
  /** touch.identifier（pointerId と一致しない端末向け） */
  private activeTouchIdentifier: number | null = null;
  private savedBodyOverflow: string | null = null;
  private savedBodyTouchAction: string | null = null;
  private dragPointerEnded = false;
  private needsUpdate = false; // データ変更とコンテナ準備のタイミングを分離するためのフラグ
  private isDestroyed = false;
  private pendingDetectChanges = false;
  /** ドロップ後の最適化API完了までオーバーレイを表示する */
  showOptimizationLock = false;
  /** mutation 成功後の refetch 失敗時は操作をロックし明示リフレッシュを促す */
  planMutationStaleLocked = false;
  private planMutationStalePlanId: number | null = null;
  private loadGanttPlanDataUseCase = inject(LoadGanttPlanDataUseCase);
  private runGanttPlanMutationUseCase = inject(RunGanttPlanMutationUseCase);
  private ganttPresenter = inject(GanttChartPresenter);
  private flashMessage = inject(FlashMessageService);
  private cdr = inject(ChangeDetectorRef);

  private _control: GanttChartViewControl = { pendingErrorFlash: null };
  get control(): GanttChartViewControl {
    return this._control;
  }
  set control(value: GanttChartViewControl) {
    this._control = applyPendingErrorFlashViewEffects(value, { flash: this.flashMessage });
    this.cdr.markForCheck();
  }

  private readonly platformId = inject(PLATFORM_ID);

  constructor(private translate: TranslateService) {}

  ngOnInit(): void {
    this.ganttPresenter.setView(this);
    // コンテナ要素がまだ利用できないため、updateChart()は呼ばずにフラグを設定
    if (this.data) {
      this.needsUpdate = true;
    }
  }

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['data'] && this.data) {
      // コンテナ要素が利用可能な場合のみupdateChart()を実行、そうでない場合はフラグを設定
      if (this.container?.nativeElement) {
        this.updateChart();
        this.needsUpdate = false;
        // データ変更後に画面更新を強制
        this.scheduleDetectChanges();
      } else {
        this.needsUpdate = true;
      }
    }
  }

  ngAfterViewInit(): void {
    if (!isPlatformBrowser(this.platformId)) {
      return;
    }
    setTimeout(() => {
      this.updateDimensions();
      if (this.needsUpdate) {
        this.updateChart();
        this.needsUpdate = false;
      }
      this.scheduleDetectChanges();
    }, 0);
    window.addEventListener('resize', this.onResize);
    if (typeof window.matchMedia === 'function') {
      this.mobileMediaQuery = window.matchMedia('(max-width: 768px)');
      this.isMobileLayout = this.mobileMediaQuery.matches;
      this.applyLayoutMargins();
      this.mobileMediaQuery.addEventListener('change', this.onMobileLayoutChange);
    }
  }

  ngOnDestroy(): void {
    if (!isPlatformBrowser(this.platformId)) {
      this.isDestroyed = true;
      return;
    }
    window.removeEventListener('resize', this.onResize);
    this.mobileMediaQuery?.removeEventListener('change', this.onMobileLayoutChange);
    this.unbindSvgTouchStartGuard();
    this.unlockMobilePageScroll();
    this.removeGlobalListeners();
    this.isDestroyed = true;
  }

  private onResize = () => {
    this.updateDimensions();
  };

  private scheduleDetectChanges() {
    if (this.pendingDetectChanges || this.isDestroyed) return;
    this.pendingDetectChanges = true;
    Promise.resolve().then(() => {
      this.pendingDetectChanges = false;
      if (!this.isDestroyed) {
        this.cdr.detectChanges();
      }
    });
  }

  toggleFieldLegend(): void {
    this.fieldLegendOpen = !this.fieldLegendOpen;
  }

  private applyLayoutMargins(): void {
    this.config.margin.left = getGanttMarginLeft(this.isMobileLayout);
  }

  private syncDragFieldContext(targetFieldIndex: number): void {
    this.dragFieldContext = resolveGanttMobileDragFieldContext({
      isMobileLayout: this.isMobileLayout,
      isDragging: this.isDragging,
      targetFieldIndex,
      originalFieldIndex: this.originalFieldIndex,
      fieldGroups: this.fieldGroups
    });
  }

  private clearDragFieldContext(): void {
    this.dragFieldContext = null;
  }

  private updateDimensions() {
    this.applyLayoutMargins();
    if (this.container) {
      const rect = this.container.nativeElement.getBoundingClientRect?.();
      if (!rect) {
        return;
      }
      const width = rect.width;
      // 横スクロールなしにするため、コンテナ幅に合わせて調整
      // 最小幅を400pxに設定（非常に狭い画面でも動作するように）
      this.config.width = clampGanttChartWidth(width);
      if (this.data) {
        this.updateChart();
      }
    }
  }

  private ganttLabelSuffixes() {
    return {
      day: this.translate.instant('plans.gantt.labels.day'),
      month: this.translate.instant('plans.gantt.labels.month'),
      quarter: this.translate.instant('plans.gantt.labels.quarter')
    };
  }

  private updateChart() {
    if (!this.data) {
      return;
    }

    this.applyLayoutMargins();

    if (this.container?.nativeElement) {
      const width = this.container.nativeElement.getBoundingClientRect().width;
      if (width > 0) {
        this.config.width = clampGanttChartWidth(width);
      }
    }

    this.fieldGroups = buildGanttFieldGroups(this.data.data.fields, this.data.data.cultivations);

    this.config.height = computeGanttChartHeight({
      marginTop: this.config.margin.top,
      rowCount: this.fieldGroups.length,
      rowHeight: this.config.rowHeight,
      marginBottom: this.config.margin.bottom
    });

    const planStartRaw = new Date(this.data.data.planning_start_date);
    const planEndRaw = new Date(this.data.data.planning_end_date);
    const { start: planStart, end: planEnd } = normalizePlanBounds(planStartRaw, planEndRaw);

    const chartWidth = this.config.width - this.config.margin.left - this.config.margin.right;
    this.syncVisibleRange(planStart, planEnd);
    this.recalculateAxis(chartWidth);

    // SVG上でドラッグ中に直接変更された属性をクリアして
    // Angularの再描画で正しい縦位置（グループ位置）が反映されるようにする
    // （特にサーバー応答後に古い inline 属性が残ると縦位置が更新されないため）
    this.sanitizeSvgBars();

    // データ更新後に画面更新を強制
    this.scheduleDetectChanges();
    setTimeout(() => this.bindSvgTouchStartGuard(), 0);
  }

  /**
   * 直接DOM操作で書き換えられたバーの属性をリセットして
   * テンプレートのバインディング値（config.barPadding 等）が反映されるようにする
   */
  private sanitizeSvgBars() {
    const svg = this.svgElement?.nativeElement;
    if (!svg) return;

    try {
      const rects = svg.querySelectorAll('rect.bar-bg');
      rects.forEach((el: Element) => {
        const r = el as SVGRectElement;
        // Yはグループの transform と組み合わせて決まるため、
        // 各rectは常に config.barPadding を使うようにリセットする
        r.setAttribute('y', this.config.barPadding.toString());
        // ドラッグ時に保存した data-original-y は不要なので削除
        if (r.hasAttribute('data-original-y')) r.removeAttribute('data-original-y');
      });

      const labels = svg.querySelectorAll('text.bar-label');
      labels.forEach((el: Element) => {
        const t = el as SVGTextElement;
        const parent = t.parentElement;
        if (!parent) return;
        const rect = parent.querySelector('rect.bar-bg') as SVGRectElement | null;
        if (!rect) return;
        const x = parseFloat(rect.getAttribute('x') || '0');
        const width = parseFloat(rect.getAttribute('width') || '0');
        const reserve = 24;
        const y = parseFloat(rect.getAttribute('y') || this.config.barPadding.toString());
        const height = parseFloat(rect.getAttribute('height') || this.config.barHeight.toString());
        const barLabel = resolveGanttBarLabelPresentation(x, width, reserve);
        const { x: labelX, y: labelY } = computeGanttBarLabelPosition({
          barX: x,
          barWidth: width,
          labelReserve: reserve,
          barY: y,
          barHeight: height
        });
        t.setAttribute('x', labelX.toString());
        t.setAttribute('y', labelY.toString());
        t.setAttribute('text-anchor', barLabel.textAnchor);
      });
    } catch (e) {
      // 万が一SVG操作で例外が出ても描画は継続する
      console.error('sanitizeSvgBars error', e);
    }
  }

  shiftVisibleRange(months: number) {
    if (!this.data || !this.visibleStartDate || !this.visibleEndDate) return;

    const nextStart = addMonths(this.visibleStartDate, months);
    this.setVisibleRangeFromStart(nextStart);
    this.recalculateAxis();
    this.scheduleDetectChanges();
  }

  private recalculateAxis(chartWidth?: number) {
    if (!this.visibleStartDate || !this.visibleEndDate) return;
    const width =
      chartWidth ?? this.config.width - this.config.margin.left - this.config.margin.right;
    this.timeScale = determineGanttTimeScale(this.visibleStartDate, this.visibleEndDate, width);
    this.months = buildGanttTimeAxisSegments({
      visibleStart: this.visibleStartDate,
      visibleEnd: this.visibleEndDate,
      marginLeft: this.config.margin.left,
      chartWidth: width,
      timeScale: this.timeScale,
      labelSuffixes: this.ganttLabelSuffixes()
    });
  }

  private syncVisibleRange(planStart: Date, planEnd: Date) {
    const planStartTime = planStart.getTime();
    const planEndTime = planEnd.getTime();

    if (
      shouldReinitializeGanttVisibleRange({
        planStartTime,
        planEndTime,
        lastPlanStartTime: this.lastPlanStartTime,
        lastPlanEndTime: this.lastPlanEndTime,
        visibleStart: this.visibleStartDate,
        visibleEnd: this.visibleEndDate
      })
    ) {
      this.initializeVisibleRange(planStart, planEnd);
      return;
    }

    if (this.lastPlanStartTime !== planStartTime || this.lastPlanEndTime !== planEndTime) {
      this.lastPlanStartTime = planStartTime;
      this.lastPlanEndTime = planEndTime;
    }
  }

  private initializeVisibleRange(planStart: Date, planEnd: Date) {
    this.lastPlanStartTime = planStart.getTime();
    this.lastPlanEndTime = planEnd.getTime();
    this.setVisibleRangeFromStart(planStart);
  }

  private setVisibleRangeFromStart(candidateStart: Date) {
    const range = buildGanttVisibleRangeFromStart(candidateStart);
    if (!range) {
      return;
    }
    this.visibleStartDate = range.startDate;
    this.visibleEndDate = range.endDate;
    this.visibleRangeLabel = range.label;
    this.emitVisibleRange();
  }

  private emitVisibleRange() {
    if (!this.visibleStartDate || !this.visibleEndDate) return;
    this.visibleRangeChange.emit({
      startDate: new Date(this.visibleStartDate),
      endDate: new Date(this.visibleEndDate),
      label: this.visibleRangeLabel
    });
  }

  getBarParams(cultivation: CultivationData) {
    if (!this.data) return null;

    return computeGanttBarParamsForPlanView({
      cultivationStart: cultivation.start_date,
      cultivationEnd: cultivation.completion_date,
      planningStartDate: this.data.data.planning_start_date,
      planningEndDate: this.data.data.planning_end_date,
      visibleStart: this.visibleStartDate,
      visibleEnd: this.visibleEndDate,
      marginLeft: this.config.margin.left,
      chartWidth: this.config.width - this.config.margin.left - this.config.margin.right
    });
  }

  overlayBarsForGroup(group: GanttFieldGroup): WeatherRescheduleGanttOverlayBar[] {
    const cultivationIds = new Set(group.cultivations.map((c) => c.id));
    return this.proposalOverlayBars.filter((bar) => cultivationIds.has(bar.cultivationId));
  }

  getOverlayBarParams(overlayBar: WeatherRescheduleGanttOverlayBar) {
    if (!this.data) return null;

    return computeGanttBarParamsForPlanView({
      cultivationStart: overlayBar.startDate,
      cultivationEnd: overlayBar.completionDate,
      planningStartDate: this.data.data.planning_start_date,
      planningEndDate: this.data.data.planning_end_date,
      visibleStart: this.visibleStartDate,
      visibleEnd: this.visibleEndDate,
      marginLeft: this.config.margin.left,
      chartWidth: this.config.width - this.config.margin.left - this.config.margin.right
    });
  }

  onPointerDown(event: PointerEvent, cultivation: CultivationData) {
    if (event.button !== 0 || this.planMutationStaleLocked) return;
    event.preventDefault();

    this.capturePointerOnSvg(event.pointerId);
    this.activePointerId = event.pointerId;
    this.dragPointerEnded = false;
    if (this.isMobileLayout) {
      this.lockMobilePageScroll();
    }

    this.isDragging = false;
    this.pointerDragDistance = 0;
    this.resetTrashDropzoneState();
    this.draggedCultivation = cultivation;
    this.dragStartX = event.clientX;
    this.dragStartY = event.clientY;

    const barGroup = this.getBarGroupElement(cultivation.id);
    if (barGroup) {
      const barBg = barGroup.querySelector('.bar-bg') as SVGRectElement;
      if (barBg) {
        this.originalBarX = parseFloat(barBg.getAttribute('x') || '0');
        const originalBarY = parseFloat(barBg.getAttribute('y') || '0');
        barBg.setAttribute('data-original-y', originalBarY.toString());
        this.originalBarY = originalBarY;
      }
    }

    if (this.data) {
      const { start: planStart, end: planEnd } = normalizePlanBounds(
        new Date(this.data.data.planning_start_date),
        new Date(this.data.data.planning_end_date)
      );
      this.dragStartDisplayStartDate = this.visibleStartDate ?? planStart;
      this.dragStartDisplayEndDate = this.visibleEndDate ?? planEnd;
    }

    this.originalFieldIndex = this.fieldGroups.findIndex((g) => g.fieldName === cultivation.field_name);
    this.lastTargetFieldIndex = -1;
    this.clearDragFieldContext();

    this.globalPointerMoveHandler = (e: PointerEvent) => this.onPointerMove(e);
    this.globalPointerUpHandler = (e: PointerEvent) => this.onPointerUp(e);
    this.globalPointerCancelHandler = (e: PointerEvent) => this.onPointerCancel(e);

    document.addEventListener('pointermove', this.globalPointerMoveHandler);
    document.addEventListener('pointerup', this.globalPointerUpHandler);
    document.addEventListener('pointercancel', this.globalPointerCancelHandler);
    if (this.isMobileLayout) {
      this.globalTouchMoveHandler = (e: TouchEvent) => this.onTouchMove(e);
      this.globalTouchEndHandler = (e: TouchEvent) => this.onTouchEnd(e);
      document.addEventListener('touchmove', this.globalTouchMoveHandler, { passive: false });
      document.addEventListener('touchend', this.globalTouchEndHandler);
    }
  }

  private capturePointerOnSvg(pointerId: number): void {
    const captureTarget = this.svgElement?.nativeElement;
    if (!captureTarget?.setPointerCapture) return;
    try {
      captureTarget.setPointerCapture(pointerId);
    } catch {
      // ignore capture failures on unsupported targets
    }
  }

  private bindSvgTouchStartGuard(): void {
    const svg = this.svgElement?.nativeElement;
    if (!svg || this.svgTouchStartHandler) return;

    this.svgTouchStartHandler = (event: TouchEvent) => this.onSvgTouchStart(event);
    svg.addEventListener('touchstart', this.svgTouchStartHandler, { capture: true });
  }

  private unbindSvgTouchStartGuard(): void {
    const svg = this.svgElement?.nativeElement;
    if (!svg || !this.svgTouchStartHandler) return;

    svg.removeEventListener('touchstart', this.svgTouchStartHandler, { capture: true });
    this.svgTouchStartHandler = null;
  }

  /**
   * touchstart は pointerdown より先に届く。バー上で preventDefault しないと
   * ブラウザが縦スクロールを奪い pointercancel → バーが指に追随しなくなる。
   */
  private onSvgTouchStart(event: TouchEvent): void {
    if (!this.isMobileLayout) return;

    const bar = (event.target as Element | null)?.closest('.cultivation-bar');
    if (!bar) return;

    const touch = event.touches.item(0);
    if (touch) {
      this.activeTouchIdentifier = touch.identifier;
    }
  }

  private lockMobilePageScroll(): void {
    if (this.savedBodyOverflow !== null) return;
    this.savedBodyOverflow = document.body.style.overflow;
    this.savedBodyTouchAction = document.body.style.touchAction;
    document.body.style.overflow = 'hidden';
    document.body.style.touchAction = 'none';
  }

  private unlockMobilePageScroll(): void {
    if (this.savedBodyOverflow === null) return;
    document.body.style.overflow = this.savedBodyOverflow;
    document.body.style.touchAction = this.savedBodyTouchAction ?? '';
    this.savedBodyOverflow = null;
    this.savedBodyTouchAction = null;
  }

  private onTouchMove(event: TouchEvent) {
    if (!this.isMobileLayout || !this.draggedCultivation || this.dragPointerEnded) return;
    event.preventDefault();

    const touch = this.pickActiveTouchFromList(event.touches);
    if (!touch) return;

    if (this.activeTouchIdentifier === null) {
      this.activeTouchIdentifier = touch.identifier;
    }

    this.applyDragFromScreenCoords(touch.clientX, touch.clientY);
  }

  private pickActiveTouchFromList(touchList: TouchList): Touch | null {
    const identifiers = collectTouchIdentifiers(touchList.length, (index) => {
      const touch = touchList.item(index);
      return touch?.identifier;
    });
    const activeId = this.activeTouchIdentifier ?? this.activePointerId;
    const index = pickGanttActiveTouchIndex(identifiers, activeId);
    if (index === null) return null;
    return touchList.item(index);
  }

  private onPointerMove(event: PointerEvent) {
    if (!this.draggedCultivation) return;
    if (this.activePointerId !== null && event.pointerId !== this.activePointerId) return;

    if (this.isDragging && this.isMobileLayout) {
      event.preventDefault();
    }

    const activated = this.applyDragFromScreenCoords(event.clientX, event.clientY);
    if (activated && this.isMobileLayout) {
      event.preventDefault();
    }
  }

  /** @returns true when drag activation threshold was crossed this call */
  private applyDragFromScreenCoords(clientX: number, clientY: number): boolean {
    if (!this.draggedCultivation) return false;

    this.pointerDragDistance = computeGanttPointerDragDistancePx(
      clientX,
      clientY,
      this.dragStartX,
      this.dragStartY
    );
    this.updateTrashDropzoneUi(clientX, clientY);

    let justActivated = false;
    if (!this.isDragging) {
      if (!shouldActivateGanttDrag(this.pointerDragDistance, this.isMobileLayout)) {
        return false;
      }
      this.isDragging = true;
      justActivated = true;

      const barGroup = this.getBarGroupElement(this.draggedCultivation.id);
      if (barGroup) {
        barGroup.classList.add('dragging');
        this.cachedBarBg = barGroup.querySelector('.bar-bg') as SVGRectElement;
        this.cachedLabel = barGroup.querySelector('.bar-label') as SVGTextElement;
        this.cachedClipRect = barGroup.querySelector(
          `#bar-label-clip-${this.draggedCultivation.id} rect`
        ) as SVGRectElement;

        if (this.cachedBarBg) {
          this.cachedBarBg.style.cursor = 'grabbing';
          this.cachedBarBg.setAttribute('opacity', '0.8');
          this.cachedBarBg.setAttribute('stroke-width', '4');
          this.cachedBarBg.setAttribute('stroke-dasharray', '5,5');

          this.barWidth = parseFloat(this.cachedBarBg.getAttribute('width') || '0');
          this.barHeight = parseFloat(this.cachedBarBg.getAttribute('height') || '0');

          const startSvgCoords = this.screenToSVGCoords(this.dragStartX, this.dragStartY);
          const currentBarY = parseFloat(this.cachedBarBg.getAttribute('y') || '0');
          this.initialMouseSvgOffset = computeGanttDragPointerSvgOffset({
            pointerSvgX: startSvgCoords.x,
            pointerSvgY: startSvgCoords.y,
            originalBarX: this.originalBarX,
            currentBarY
          });
        }
      }
    }

    const currentSvgCoords = this.screenToSVGCoords(clientX, clientY);
    const originalBarY = this.cachedBarBg
      ? parseFloat(this.cachedBarBg.getAttribute('data-original-y') || '0')
      : this.originalBarY;
    const dragPosition = computeGanttDragBarSvgPosition({
      pointerSvgX: currentSvgCoords.x,
      pointerSvgY: currentSvgCoords.y,
      initialOffset: this.initialMouseSvgOffset,
      originalBarY,
      originalFieldIndex: this.originalFieldIndex,
      rowHeight: this.config.rowHeight,
      fieldCount: this.fieldGroups.length,
      headerHeight: this.config.margin.top
    });

    if (dragPosition.targetFieldIndex !== this.lastTargetFieldIndex && this.highlightRect) {
      if (dragPosition.rowHighlight.visible) {
        this.highlightRect.nativeElement.setAttribute('y', dragPosition.rowHighlight.y.toString());
        this.highlightRect.nativeElement.setAttribute(
          'height',
          dragPosition.rowHighlight.height.toString()
        );
        this.highlightRect.nativeElement.setAttribute(
          'opacity',
          dragPosition.rowHighlight.opacity.toString()
        );
      } else {
        this.highlightRect.nativeElement.setAttribute('opacity', '0');
      }

      this.lastTargetFieldIndex = dragPosition.targetFieldIndex;
      this.syncDragFieldContext(dragPosition.targetFieldIndex);
    }

    if (this.cachedBarBg) {
      this.cachedBarBg.setAttribute('x', dragPosition.barX.toString());
      this.cachedBarBg.setAttribute('y', dragPosition.barY.toString());

      if (this.cachedLabel) {
        const label = computeGanttBarLabelPosition({
          barX: dragPosition.barX,
          barWidth: this.barWidth,
          labelReserve: 0,
          barY: dragPosition.barY,
          barHeight: this.barHeight
        });
        this.cachedLabel.setAttribute('x', label.x.toString());
        this.cachedLabel.setAttribute('y', label.y.toString());
      }

      this.syncCachedBarLabelClipRect(dragPosition.barX, dragPosition.barY);
    }

    return justActivated;
  }

  /**
   * デスクトップではジェスチャ中断時に commit せず元へ戻す。
   * モバイル touch では scroll 競合の偽 cancel が多く、指を離す前に走ると adjust が誤発火するため無視する
   * （commit は pointerup / touchEnd のみ）。
   */
  private onPointerCancel(event: PointerEvent) {
    if (!this.draggedCultivation) return;
    if (this.activePointerId !== null && event.pointerId !== this.activePointerId) return;
    if (shouldIgnoreGanttPointerCancel(this.isMobileLayout)) {
      return;
    }

    this.releaseActivePointerCapture(event);
    this.activePointerId = null;

    if (this.highlightRect) {
      this.highlightRect.nativeElement.setAttribute('opacity', '0');
    }

    this.restoreDraggedBarSvgToOriginal();
    this.resetVisualState();
    this.isDragging = false;
    this.draggedCultivation = null;
    this.dragStartDisplayStartDate = null;
    this.dragStartDisplayEndDate = null;
    this.clearTrashDropzoneUi();
    this.removeGlobalListeners();
  }

  /** touch 経路で pointercancel 後に pointerup が来ない場合の commit フォールバック */
  private onTouchEnd(event: TouchEvent) {
    if (!this.isMobileLayout || !this.draggedCultivation || this.dragPointerEnded) return;

    const changedTouchIds = collectTouchIdentifiers(event.changedTouches.length, (index) => {
      const touch = event.changedTouches.item(index);
      return touch?.identifier;
    });
    const activeId = this.activeTouchIdentifier ?? this.activePointerId;
    const touchIndex = pickGanttActiveTouchIndex(changedTouchIds, activeId);
    if (touchIndex === null) return;

    const touch = event.changedTouches.item(touchIndex);
    if (!touch) return;

    this.dragPointerEnded = true;
    this.activePointerId = null;
    this.activeTouchIdentifier = null;
    this.finishPointerDrag(touch.clientX, touch.clientY);
  }

  private onPointerUp(event: PointerEvent) {
    if (!this.draggedCultivation) return;
    if (this.activePointerId !== null && event.pointerId !== this.activePointerId) return;
    if (this.dragPointerEnded) return;

    this.dragPointerEnded = true;
    this.releaseActivePointerCapture(event);
    this.activePointerId = null;
    this.finishPointerDrag(event.clientX, event.clientY);
  }

  private finishPointerDrag(clientX: number, clientY: number) {
    if (!this.draggedCultivation) return;

    // ハイライトを非表示
    if (this.highlightRect) {
      this.highlightRect.nativeElement.setAttribute('opacity', '0');
    }

    if (this.isDragging && this.isPointerOverTrash(clientX, clientY)) {
      const cultivationToRemove = this.draggedCultivation;
      this.resetVisualState();
      this.isDragging = false;
      this.draggedCultivation = null;
      this.dragStartDisplayStartDate = null;
      this.dragStartDisplayEndDate = null;
      this.clearTrashDropzoneUi();
      this.removeGlobalListeners();
      this.confirmRemoveCultivation(cultivationToRemove);
      return;
    }

    const cultivationId = this.draggedCultivation.id;
    const originalFieldName = this.draggedCultivation.field_name;
    const displayRange = this.getEffectiveDisplayRange();
    const layout = buildGanttDragDropLayout({
      marginLeft: this.config.margin.left,
      chartWidth: this.config.width - this.config.margin.left - this.config.margin.right,
      rowHeight: this.config.rowHeight,
      displayStart: displayRange.start,
      displayEnd: displayRange.end
    });

    const barX = this.cachedBarBg
      ? parseFloat(this.cachedBarBg.getAttribute('x') || '0')
      : this.originalBarX;
    const barY = this.cachedBarBg
      ? parseFloat(this.cachedBarBg.getAttribute('y') || '0')
      : this.originalBarY;
    const originalBarY = this.cachedBarBg
      ? parseFloat(this.cachedBarBg.getAttribute('data-original-y') || '0')
      : this.originalBarY;

    const commit = resolveGanttDragCommit({
      barX,
      barY,
      originalBarY,
      originalBarX: this.originalBarX,
      originalFieldIndex: this.originalFieldIndex,
      originalFieldName,
      fieldGroups: this.fieldGroups,
      layout
    });

    if (this.isDragging) {
      if (commit.shouldCommit && this.data) {
        if (this.planMutationStaleLocked) {
          this.resetBarPosition();
        } else {
          const cultivation = this.data.data.cultivations.find((c) => c.id === cultivationId);
          if (cultivation) {
            applyGanttCultivationMove({
              cultivation,
              fieldGroups: this.fieldGroups,
              newFieldName: commit.newFieldName,
              newFieldIndex: commit.newFieldIndex,
              newStartDate: commit.newStartDate
            });
            this.updateChart();
          }

          // ドロップ後、最適化完了までスクリーンロックを表示
          this.showOptimizationLock = true;
          if (this.learningOrchestrationAdjust) {
            this.adjustOrchestrationStarted.emit();
          }
          this.scheduleDetectChanges();
          // API呼び出し
          this.adjustCultivation(
            cultivationId,
            commit.newFieldName,
            commit.newFieldIndex,
            commit.newStartDate
          );
        }
      } else {
        this.resetBarPosition();
      }
    } else {
      this.resetBarPosition();
    }

    if (!this.isDragging && this.draggedCultivation) {
      this.cultivationSelected.emit({
        cultivationId: this.draggedCultivation.id,
        planType: this.planType
      });
    }

    // ドラッグ終了時のビジュアルリセット
    this.resetVisualState();

    // 状態をクリア
    this.isDragging = false;
    this.draggedCultivation = null;
    this.dragStartDisplayStartDate = null;
    this.dragStartDisplayEndDate = null;
    this.clearTrashDropzoneUi();
    this.removeGlobalListeners();
  }

  private removeGlobalListeners() {
    if (this.globalPointerMoveHandler) {
      document.removeEventListener('pointermove', this.globalPointerMoveHandler);
      this.globalPointerMoveHandler = null;
    }
    if (this.globalPointerUpHandler) {
      document.removeEventListener('pointerup', this.globalPointerUpHandler);
      this.globalPointerUpHandler = null;
    }
    if (this.globalPointerCancelHandler) {
      document.removeEventListener('pointercancel', this.globalPointerCancelHandler);
      this.globalPointerCancelHandler = null;
    }
    if (this.globalTouchMoveHandler) {
      document.removeEventListener('touchmove', this.globalTouchMoveHandler);
      this.globalTouchMoveHandler = null;
    }
    if (this.globalTouchEndHandler) {
      document.removeEventListener('touchend', this.globalTouchEndHandler);
      this.globalTouchEndHandler = null;
    }
    this.activeTouchIdentifier = null;
    this.unlockMobilePageScroll();
  }

  private releaseActivePointerCapture(event: PointerEvent): void {
    const captureTarget = this.svgElement?.nativeElement;
    if (captureTarget?.releasePointerCapture) {
      try {
        if (captureTarget.hasPointerCapture?.(event.pointerId)) {
          captureTarget.releasePointerCapture(event.pointerId);
        }
      } catch {
        // ignore
      }
    }
  }

  private restoreDraggedBarSvgToOriginal(): void {
    if (!this.cachedBarBg?.setAttribute) return;
    const originalBarY = parseFloat(
      this.cachedBarBg.getAttribute('data-original-y') || String(this.originalBarY),
    );
    this.cachedBarBg.setAttribute('x', this.originalBarX.toString());
    this.cachedBarBg.setAttribute('y', originalBarY.toString());
    if (this.cachedLabel?.setAttribute) {
      const label = computeGanttBarLabelPosition({
        barX: this.originalBarX,
        barWidth: this.barWidth,
        labelReserve: 0,
        barY: originalBarY,
        barHeight: this.barHeight
      });
      this.cachedLabel.setAttribute('x', label.x.toString());
      this.cachedLabel.setAttribute('y', label.y.toString());
    }
    this.syncCachedBarLabelClipRect(this.originalBarX, originalBarY);
  }

  private syncCachedBarLabelClipRect(barX: number, barY: number): void {
    if (!this.cachedClipRect?.setAttribute) return;
    this.cachedClipRect.setAttribute('x', barX.toString());
    this.cachedClipRect.setAttribute('y', barY.toString());
    this.cachedClipRect.setAttribute('width', this.barWidth.toString());
    this.cachedClipRect.setAttribute('height', this.barHeight.toString());
  }

  private updateTrashDropzoneUi(clientX: number, clientY: number) {
    if (
      !shouldShowGanttTrashDropzone({
        isMobileLayout: this.isMobileLayout,
        isDragging: this.isDragging,
        pointerDragDistance: this.pointerDragDistance
      }) ||
      !this.draggedCultivation
    ) {
      this.clearTrashDropzoneUi();
      return;
    }
    if (!this.showTrashDropzone) {
      this.showTrashDropzone = true;
      this.scheduleDetectChanges();
    }
    const overTrash = this.isPointerOverTrash(clientX, clientY);
    if (this.trashDropzoneActive !== overTrash) {
      this.trashDropzoneActive = overTrash;
      this.scheduleDetectChanges();
    }
  }

  private resetTrashDropzoneState(): void {
    this.showTrashDropzone = false;
    this.trashDropzoneActive = false;
  }

  private clearTrashDropzoneUi() {
    if (!this.showTrashDropzone && !this.trashDropzoneActive) return;
    this.resetTrashDropzoneState();
    this.scheduleDetectChanges();
  }

  private isPointerOverTrash(clientX: number, clientY: number): boolean {
    const el = this.trashDropzone?.nativeElement;
    if (!el) return false;
    return isPointInsideClientRect(clientX, clientY, el.getBoundingClientRect());
  }

  private screenToSVGCoords(screenX: number, screenY: number): { x: number; y: number } {
    if (!this.svgElement?.nativeElement) {
      console.warn('SVG element is null, returning screen coordinates');
      return { x: screenX, y: screenY };
    }

    const svg = this.svgElement.nativeElement;
    const pt = svg.createSVGPoint();
    pt.x = screenX;
    pt.y = screenY;
    const ctm = svg.getScreenCTM();
    if (ctm) {
      return pt.matrixTransform(ctm.inverse());
    }
    return { x: screenX, y: screenY };
  }

  resetBarPosition(): void {
    if (!this.data) return;
    this.loadGanttPlanDataUseCase.execute({
      planType: this.planType,
      planId: this.data.data.id,
      purpose: 'reset_bar'
    });
  }

  requestPlanRefresh(planId: number): void {
    this.loadGanttPlanDataUseCase.execute({
      planType: this.planType,
      planId,
      purpose: 'refresh'
    });
  }

  reloadPlanData(): void {
    if (!this.planId) {
      return;
    }
    this.requestPlanRefresh(this.planId);
  }

  reloadPlanDataFromStaleLock(): void {
    if (!this.planMutationStaleLocked || this.planMutationStalePlanId == null) {
      return;
    }
    this.requestPlanRefresh(this.planMutationStalePlanId);
  }

  engagePlanMutationStaleLock(planId: number): void {
    this.planMutationStaleLocked = true;
    this.planMutationStalePlanId = planId;
    this.showOptimizationLock = false;
    this.scheduleDetectChanges();
  }

  clearPlanMutationStaleLock(): void {
    this.planMutationStaleLocked = false;
    this.planMutationStalePlanId = null;
    this.scheduleDetectChanges();
  }

  applyBarResetPlanData(planData: CultivationPlanData): void {
    this.data = planData;
    this.updateChart();
  }

  private getBarGroupElement(cultivationId: number): SVGGElement | null {
    const svg = this.svgElement?.nativeElement;
    if (!svg) return null;
    return svg.querySelector(`g.cultivation-bar[data-id="${cultivationId}"]`) as SVGGElement;
  }

  private resetVisualState() {
    const barGroup = this.draggedCultivation 
      ? this.getBarGroupElement(this.draggedCultivation.id)
      : null;

    if (barGroup) {
      barGroup.classList.remove('dragging');
    }

    if (this.cachedBarBg) {
      this.cachedBarBg.style.cursor = 'grab';
      this.cachedBarBg.setAttribute('opacity', '0.95');
      this.cachedBarBg.setAttribute('stroke-width', '2.5');
      this.cachedBarBg.removeAttribute('stroke-dasharray');
    }

    // キャッシュをクリア
    this.cachedBarBg = null;
    this.cachedLabel = null;
    this.cachedClipRect = null;
    this.lastTargetFieldIndex = -1;
    this.clearDragFieldContext();
  }

  private getEffectiveDisplayRange(): { start: Date; end: Date } {
    const { start: planStart, end: planEnd } = parseGanttPlanBounds(
      this.data?.data?.planning_start_date,
      this.data?.data?.planning_end_date
    );
    return resolveGanttEffectiveDisplayRange({
      dragStartDisplayStart: this.dragStartDisplayStartDate,
      dragStartDisplayEnd: this.dragStartDisplayEndDate,
      visibleStart: this.visibleStartDate,
      visibleEnd: this.visibleEndDate,
      planStart,
      planEnd
    });
  }

  private adjustCultivation(
    cultivationId: number,
    _newFieldName: string,
    newFieldIndex: number,
    newStartDate: Date
  ) {
    if (!this.data || this.planMutationStaleLocked) return;

    const planId = this.data.data.id;
    const targetField = this.fieldGroups[newFieldIndex];
    if (!targetField) return;

    this.runGanttPlanMutationUseCase.execute({
      planType: this.planType,
      planId,
      command: {
        kind: 'adjustCultivationMove',
        cultivationId,
        toFieldId: targetField.fieldId,
        newStartDate
      },
      presentation: {
        onRefetchFailure: 'update_chart',
        revertBarOnMessageFailure: true
      }
    });
  }

  toggleCropPalette() {
    this.isCropPaletteOpen = !this.isCropPaletteOpen;
    this.selectedCrop = null;
  }

  selectCrop(crop: AvailableCropData) {
    this.selectedCrop = crop;
    this.confirmAddCrop();
  }

  confirmAddCrop() {
    if (!this.data || !this.selectedCrop || this.planMutationStaleLocked) return;
    const planId = this.data.data.id;
    this.showOptimizationLock = true;
    const { start: planStart, end: planEnd } = parseGanttPlanBounds(
      this.data.data.planning_start_date,
      this.data.data.planning_end_date
    );
    const displayRange = buildGanttAddCropDisplayRange({
      visibleStart: this.visibleStartDate,
      visibleEnd: this.visibleEndDate,
      planStart,
      planEnd
    });
    const payload: GanttAddCropRequest = {
      crop_id: this.selectedCrop.id,
      ...(displayRange.start && { display_start_date: displayRange.start }),
      ...(displayRange.end && { display_end_date: displayRange.end })
    };

    this.runGanttPlanMutationUseCase.execute({
      planType: this.planType,
      planId,
      command: { kind: 'addCrop', payload },
      presentation: {
        onSuccess: (data) => {
          this.isCropPaletteOpen = false;
          this.selectedCrop = null;
          this.applyRefreshedPlanData(data);
        }
      }
    });
  }

  confirmRemoveCultivation(cultivation: CultivationData) {
    if (!this.data) return;
    this.pendingDeleteAction = { type: 'cultivation', cultivation };
    this.deleteConfirmDialogRef?.nativeElement?.showModal();
  }

  confirmRemoveField(group: GanttFieldGroup) {
    if (!this.data || group.cultivations.length > 0) return;
    this.pendingDeleteAction = { type: 'field', group };
    this.deleteConfirmDialogRef?.nativeElement?.showModal();
  }

  get deleteConfirmMessage(): string {
    if (!this.pendingDeleteAction) {
      return '';
    }
    if (this.pendingDeleteAction.type === 'cultivation') {
      return this.translate.instant('js.gantt.confirm_delete_crop', {
        crop_name: this.pendingDeleteAction.cultivation.crop_name
      });
    }
    return this.translate.instant('js.gantt.confirm_delete_field', {
      field_name: this.pendingDeleteAction.group.fieldName
    });
  }

  confirmDeleteAction(): void {
    const action = this.pendingDeleteAction;
    this.deleteConfirmDialogRef?.nativeElement?.close();
    this.pendingDeleteAction = null;
    if (!action || !this.data || this.planMutationStaleLocked) {
      return;
    }

    const planId = this.data.data.id;
    this.showOptimizationLock = true;

    if (action.type === 'cultivation') {
      this.runGanttPlanMutationUseCase.execute({
        planType: this.planType,
        planId,
        command: { kind: 'removeCultivation', cultivationId: action.cultivation.id }
      });
      return;
    }

    this.runGanttPlanMutationUseCase.execute({
      planType: this.planType,
      planId,
      command: { kind: 'removeField', fieldId: action.group.fieldId }
    });
  }

  cancelDeleteConfirmDialog(event?: Event): void {
    event?.preventDefault();
    this.deleteConfirmDialogRef?.nativeElement?.close();
    this.pendingDeleteAction = null;
  }

  onDeleteConfirmDialogBackdropClick(event: MouseEvent): void {
    if (event.target === this.deleteConfirmDialogRef?.nativeElement) {
      this.cancelDeleteConfirmDialog();
    }
  }

  toggleFieldForm() {
    this.fieldFormVisible = !this.fieldFormVisible;
    if (!this.fieldFormVisible) {
      this.newFieldName = '';
      this.newFieldArea = null;
    }
  }

  confirmAddField() {
    if (!this.data || !this.newFieldName || !this.newFieldArea || this.planMutationStaleLocked) return;
    const planId = this.data.data.id;
    this.isFieldFormLoading = true;
    this.showOptimizationLock = true;

    this.runGanttPlanMutationUseCase.execute({
      planType: this.planType,
      planId,
      command: {
        kind: 'addField',
        payload: {
          field_name: this.newFieldName,
          field_area: Number(this.newFieldArea)
        }
      },
      presentation: {
        onSuccess: (data) => {
          this.fieldFormVisible = false;
          this.newFieldName = '';
          this.newFieldArea = null;
          this.applyRefreshedPlanData(data);
        }
      }
    });
  }

  applyRefreshedPlanData(planData: CultivationPlanData): void {
    this.data = planData;
    this.updateChart();
    this.showOptimizationLock = false;
    this.clearPlanMutationStaleLock();
    this.scheduleDetectChanges();
  }

  notifyPlanMutated(): void {
    this.planMutated.emit();
  }

  updateChartOnly(): void {
    this.updateChart();
    this.showOptimizationLock = false;
    this.scheduleDetectChanges();
  }

  clearOptimizationLock(): void {
    this.showOptimizationLock = false;
    this.scheduleDetectChanges();
  }

  setFieldFormLoading(loading: boolean): void {
    this.isFieldFormLoading = loading;
  }

  ganttChartSummaryAriaLabel(): string {
    const fieldCount = this.fieldGroups.length;
    const cultivationCount = this.fieldGroups.reduce(
      (total, group) => total + group.cultivations.length,
      0
    );
    return this.translate.instant(GANTT_I18N_KEYS.a11y.chartSummary, {
      fieldCount,
      cultivationCount
    });
  }

  fieldRowAriaLabel(group: GanttFieldGroup, index: number): string {
    return this.translate.instant(GANTT_I18N_KEYS.a11y.fieldRow, {
      index: formatGanttFieldRowIndexLabel(index),
      fieldName: group.fieldName,
      cropCount: group.cultivations.length
    });
  }

  cultivationBarAriaLabel(cultivation: CultivationData): string {
    return this.translate.instant(GANTT_I18N_KEYS.a11y.cultivationBar, {
      cropName: cultivation.crop_name,
      fieldName: cultivation.field_name,
      startDate: cultivation.start_date,
      endDate: cultivation.completion_date
    });
  }

  cultivationAriaSelected(cultivationId: number): 'true' | null {
    return this.selectedCultivationId === cultivationId ? 'true' : null;
  }

  yearLabelPlacement(month: GanttTimeAxisSegment, isLastSegment: boolean) {
    return resolveGanttYearLabelPlacement({
      segmentX: month.x,
      segmentWidth: month.width,
      chartAreaRightX: this.config.width - this.config.margin.right,
      isLastSegment
    });
  }

  barLabelPresentation(barX: number, barWidth: number) {
    return resolveGanttBarLabelPresentation(barX, barWidth);
  }
}
