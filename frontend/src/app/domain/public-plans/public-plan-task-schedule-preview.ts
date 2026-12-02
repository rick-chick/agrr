export interface PublicPlanTaskSchedulePreviewItem {
  scheduled_date: string | null;
  task_name: string;
  crop_name: string;
  category: string;
}

export interface PublicPlanTaskSchedulePreview {
  items: PublicPlanTaskSchedulePreviewItem[];
  total_count: number;
  remaining_count: number;
  task_schedule_sync_state: string;
}