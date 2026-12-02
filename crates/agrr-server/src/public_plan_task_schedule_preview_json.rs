//! JSON shape for `GET /api/v1/public_plans/cultivation_plans/:id/task_schedule_preview`.

use agrr_domain::cultivation_plan::dtos::PublicPlanTaskSchedulePreview;
use serde_json::{json, Value};

pub fn to_json_body(dto: PublicPlanTaskSchedulePreview) -> Value {
    json!({
        "items": dto
            .items
            .into_iter()
            .map(|item| {
                json!({
                    "scheduled_date": item.scheduled_date,
                    "task_name": item.task_name,
                    "crop_name": item.crop_name,
                    "category": item.category,
                })
            })
            .collect::<Vec<Value>>(),
        "total_count": dto.total_count,
        "remaining_count": dto.remaining_count,
        "task_schedule_sync_state": dto.task_schedule_sync_state,
    })
}