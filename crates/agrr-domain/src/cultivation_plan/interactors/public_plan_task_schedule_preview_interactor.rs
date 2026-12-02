//! Ruby: `Domain::CultivationPlan::Interactors::PublicPlanTaskSchedulePreviewInteractor`

use crate::cultivation_plan::dtos::public_plan_task_schedule_preview::{
    PublicPlanTaskSchedulePreview, PublicPlanTaskSchedulePreviewItem,
};
use crate::cultivation_plan::dtos::task_schedule_timeline_snapshot::{
    TaskScheduleTimelineSnapshot,
};
use crate::cultivation_plan::gateways::{
    CultivationPlanGateway, CultivationPlanPrivateSnapshotReadGateway,
};
use crate::cultivation_plan::policies::plan_read_authorization;
use crate::cultivation_plan::ports::PublicPlanTaskSchedulePreviewOutputPort;
use crate::shared::exceptions::RecordNotFoundError;

const PREVIEW_ITEM_LIMIT: usize = 3;

pub struct PublicPlanTaskSchedulePreviewInteractor<'a, O, G, R> {
    output_port: &'a mut O,
    plan_id: i64,
    plan_gateway: &'a G,
    private_read_gateway: &'a R,
}

impl<'a, O, G, R> PublicPlanTaskSchedulePreviewInteractor<'a, O, G, R>
where
    O: PublicPlanTaskSchedulePreviewOutputPort,
    G: CultivationPlanGateway,
    R: CultivationPlanPrivateSnapshotReadGateway,
{
    pub fn new(
        output_port: &'a mut O,
        plan_id: i64,
        plan_gateway: &'a G,
        private_read_gateway: &'a R,
    ) -> Self {
        Self {
            output_port,
            plan_id,
            plan_gateway,
            private_read_gateway,
        }
    }

    pub fn call(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let plan = match self.plan_gateway.find_by_id(self.plan_id) {
            Ok(plan) => plan,
            Err(err) if err.downcast_ref::<RecordNotFoundError>().is_some() => {
                self.output_port.on_not_found();
                return Ok(());
            }
            Err(err) => return Err(err),
        };

        if !plan_read_authorization::public_plan(&plan.plan_type) {
            self.output_port.on_not_found();
            return Ok(());
        }

        let read_model = match self
            .private_read_gateway
            .find_task_schedule_timeline_by_plan_id(self.plan_id)
        {
            Ok(snapshot) => snapshot,
            Err(err) if err.downcast_ref::<RecordNotFoundError>().is_some() => {
                self.output_port.on_not_found();
                return Ok(());
            }
            Err(err) => return Err(err),
        };

        let preview = build_preview(&read_model);
        self.output_port.on_success(preview);
        Ok(())
    }
}

fn build_preview(snapshot: &TaskScheduleTimelineSnapshot) -> PublicPlanTaskSchedulePreview {
    let mut flat: Vec<FlatScheduleItem> = Vec::new();
    for field in &snapshot.fields {
        for schedule in &field.schedules {
            for item in &schedule.items {
                if item.status == "skipped" || item.cancelled_at.is_some() {
                    continue;
                }
                flat.push(FlatScheduleItem {
                    scheduled_date: item.scheduled_date.clone(),
                    task_name: item.name.clone(),
                    crop_name: field.crop_name.clone(),
                    category: schedule.category.clone(),
                    sort_key: item
                        .scheduled_date
                        .clone()
                        .unwrap_or_else(|| "9999-12-31".into()),
                });
            }
        }
    }
    flat.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.crop_name.cmp(&b.crop_name))
            .then_with(|| a.task_name.cmp(&b.task_name))
            .then_with(|| a.category.cmp(&b.category))
    });

    let total_count = flat.len();
    let preview_count = total_count.min(PREVIEW_ITEM_LIMIT);
    let remaining_count = total_count.saturating_sub(PREVIEW_ITEM_LIMIT);

    let items = flat
        .into_iter()
        .take(preview_count)
        .map(|row| PublicPlanTaskSchedulePreviewItem {
            scheduled_date: row.scheduled_date,
            task_name: row.task_name,
            crop_name: row.crop_name,
            category: row.category,
        })
        .collect();

    PublicPlanTaskSchedulePreview {
        items,
        total_count,
        remaining_count,
        task_schedule_sync_state: snapshot.plan.task_schedule_sync_state.clone(),
    }
}

struct FlatScheduleItem {
    scheduled_date: Option<String>,
    task_name: String,
    crop_name: String,
    category: String,
    sort_key: String,
}

#[cfg(test)]
mod interactors_public_plan_task_schedule_preview_interactor_test_inline {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/test/cultivation_plan/interactors_public_plan_task_schedule_preview_interactor_test.rs"
    ));
}