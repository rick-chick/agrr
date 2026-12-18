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

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::cultivation_plan::dtos::public_plan_task_schedule_preview::{
        PublicPlanTaskSchedulePreview, PublicPlanTaskSchedulePreviewItem,
    };

    #[test]
    fn to_json_body_maps_preview_items_counts_and_sync_state() {
        let body = to_json_body(PublicPlanTaskSchedulePreview {
            items: vec![
                PublicPlanTaskSchedulePreviewItem {
                    scheduled_date: Some("2026-06-01".into()),
                    task_name: "中耕".into(),
                    crop_name: "トマト".into(),
                    category: "general".into(),
                },
                PublicPlanTaskSchedulePreviewItem {
                    scheduled_date: None,
                    task_name: "追肥".into(),
                    crop_name: "トマト".into(),
                    category: "fertilizing".into(),
                },
            ],
            total_count: 4,
            remaining_count: 2,
            task_schedule_sync_state: "ready".into(),
        });

        assert_eq!(body["total_count"], 4);
        assert_eq!(body["remaining_count"], 2);
        assert_eq!(body["task_schedule_sync_state"], "ready");
        let items = body["items"].as_array().expect("items array");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["scheduled_date"], "2026-06-01");
        assert_eq!(items[0]["task_name"], "中耕");
        assert_eq!(items[0]["crop_name"], "トマト");
        assert_eq!(items[0]["category"], "general");
        assert!(items[1]["scheduled_date"].is_null());
        assert_eq!(items[1]["task_name"], "追肥");
    }

    #[test]
    fn to_json_body_serializes_empty_preview_with_syncing_state() {
        let body = to_json_body(PublicPlanTaskSchedulePreview {
            items: vec![],
            total_count: 0,
            remaining_count: 0,
            task_schedule_sync_state: "syncing".into(),
        });

        assert_eq!(body["total_count"], 0);
        assert_eq!(body["remaining_count"], 0);
        assert_eq!(body["task_schedule_sync_state"], "syncing");
        assert_eq!(body["items"].as_array().map(Vec::len), Some(0));
    }
}
