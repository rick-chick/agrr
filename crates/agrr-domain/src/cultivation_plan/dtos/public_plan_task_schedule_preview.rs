//! Ruby: `Domain::CultivationPlan::Dtos::PublicPlanTaskSchedulePreview`

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicPlanTaskSchedulePreview {
    pub items: Vec<PublicPlanTaskSchedulePreviewItem>,
    pub total_count: usize,
    pub remaining_count: usize,
    pub task_schedule_sync_state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicPlanTaskSchedulePreviewItem {
    pub scheduled_date: Option<String>,
    pub task_name: String,
    pub crop_name: String,
    pub category: String,
}