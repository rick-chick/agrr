// Tests for `interactors/public_plan_task_schedule_preview_interactor.rs`.

use crate::cultivation_plan::dtos::public_plan_task_schedule_preview::{
    PublicPlanTaskSchedulePreview, PublicPlanTaskSchedulePreviewItem,
};
use crate::cultivation_plan::dtos::task_schedule_timeline_snapshot::{
    TaskScheduleTimelineFieldRead, TaskScheduleTimelinePlanRead, TaskScheduleTimelineScheduleItemRead,
    TaskScheduleTimelineScheduleRead, TaskScheduleTimelineSnapshot,
};
use crate::cultivation_plan::dtos::CultivationPlanCreateAttrs;
use crate::cultivation_plan::entities::{CultivationPlanEntity, FieldCultivationEntity};
use crate::cultivation_plan::gateways::{
    CultivationPlanGateway, CultivationPlanPrivateSnapshotReadGateway,
};
use crate::cultivation_plan::interactors::PublicPlanTaskSchedulePreviewInteractor;
use crate::cultivation_plan::ports::PublicPlanTaskSchedulePreviewOutputPort;
use crate::shared::exceptions::RecordNotFoundError;
use crate::shared::user::User;
use std::sync::{Arc, Mutex};

struct SpyOutput {
    success: Arc<Mutex<Option<PublicPlanTaskSchedulePreview>>>,
    not_found_calls: Arc<Mutex<u32>>,
}
impl PublicPlanTaskSchedulePreviewOutputPort for SpyOutput {
    fn on_success(&mut self, dto: PublicPlanTaskSchedulePreview) {
        *self.success.lock().unwrap() = Some(dto);
    }
    fn on_not_found(&mut self) {
        *self.not_found_calls.lock().unwrap() += 1;
    }
}

struct StubPlanGateway {
    plan: Result<CultivationPlanEntity, Box<dyn std::error::Error + Send + Sync>>,
}
impl CultivationPlanGateway for StubPlanGateway {
    fn find_by_id(
        &self,
        _: i64,
    ) -> Result<CultivationPlanEntity, Box<dyn std::error::Error + Send + Sync>> {
        match &self.plan {
            Ok(p) => Ok(p.clone()),
            Err(_) => Err(Box::new(RecordNotFoundError)),
        }
    }
    fn create(
        &self,
        _: &CultivationPlanCreateAttrs,
    ) -> Result<CultivationPlanEntity, Box<dyn std::error::Error + Send + Sync>> {
        unimplemented!()
    }
    fn update(
        &self,
        _: i64,
        _: std::collections::HashMap<String, String>,
    ) -> Result<CultivationPlanEntity, Box<dyn std::error::Error + Send + Sync>> {
        unimplemented!()
    }
    fn list_by_plan_id(
        &self,
        _: i64,
    ) -> Result<Vec<FieldCultivationEntity>, Box<dyn std::error::Error + Send + Sync>> {
        unimplemented!()
    }
    fn within_transaction<F, T>(
        &self,
        block: F,
    ) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce() -> Result<T, Box<dyn std::error::Error + Send + Sync>>,
    {
        block()
    }
    fn private_owned_plan_display_name(
        &self,
        _: &User,
        _: i64,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        unimplemented!()
    }
    fn delete(
        &self,
        _: i64,
        _: &User,
        _: &str,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
        unimplemented!()
    }
}

struct StubSnapshotGateway {
    snapshot: Result<TaskScheduleTimelineSnapshot, Box<dyn std::error::Error + Send + Sync>>,
    calls: Arc<Mutex<u32>>,
}
impl CultivationPlanPrivateSnapshotReadGateway for StubSnapshotGateway {
    fn find_task_schedule_timeline_by_plan_id(
        &self,
        _: i64,
    ) -> Result<TaskScheduleTimelineSnapshot, Box<dyn std::error::Error + Send + Sync>> {
        *self.calls.lock().unwrap() += 1;
        match &self.snapshot {
            Ok(s) => Ok(s.clone()),
            Err(_) => Err(Box::new(RecordNotFoundError)),
        }
    }
    fn find_plan_read_snapshot_by_plan_id(
        &self,
        _: i64,
    ) -> Result<
        crate::cultivation_plan::dtos::PrivatePlanReadSnapshot,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        unimplemented!()
    }
    fn find_optimization_snapshot_by_plan_id(
        &self,
        _: i64,
    ) -> Result<
        crate::cultivation_plan::dtos::OptimizationPlanSnapshot,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        unimplemented!()
    }
}

fn public_plan_entity() -> CultivationPlanEntity {
    CultivationPlanEntity {
        id: 42,
        farm_id: 1,
        user_id: 1,
        organization_id: None,
        total_area: 10.0,
        plan_type: "public".into(),
        plan_year: Some(2026),
        plan_name: Some("Public".into()),
        planning_start_date: None,
        planning_end_date: None,
        status: Some("completed".into()),
        session_id: None,
        display_name: None,
        optimization_phase: None,
        optimization_phase_message: None,
        cultivation_plan_crops_count: 1,
        cultivation_plan_fields_count: 1,
        created_at: None,
        updated_at: None,
    }
}

fn private_plan_entity() -> CultivationPlanEntity {
    let mut plan = public_plan_entity();
    plan.plan_type = "private".into();
    plan
}

fn schedule_item(name: &str, date: &str) -> TaskScheduleTimelineScheduleItemRead {
    TaskScheduleTimelineScheduleItemRead {
        id: 1,
        name: name.into(),
        task_type: "field_work".into(),
        scheduled_date: Some(date.into()),
        stage_name: None,
        stage_order: None,
        gdd_trigger: None,
        gdd_tolerance: None,
        priority: None,
        source: "agrr".into(),
        weather_dependency: None,
        time_per_sqm: None,
        amount: None,
        amount_unit: None,
        status: "planned".into(),
        agricultural_task_id: None,
        field_cultivation_id: 9,
        agricultural_task: None,
        rescheduled_at: None,
        cancelled_at: None,
        completed: false,
        work_records: vec![],
    }
}

fn snapshot_with_items(dates: &[(&str, &str)]) -> TaskScheduleTimelineSnapshot {
    let items: Vec<TaskScheduleTimelineScheduleItemRead> = dates
        .iter()
        .enumerate()
        .map(|(i, (name, date))| {
            let mut item = schedule_item(name, date);
            item.id = i as i64 + 1;
            item
        })
        .collect();
    TaskScheduleTimelineSnapshot {
        plan: TaskScheduleTimelinePlanRead {
            id: 42,
            display_name: "Plan".into(),
            status: "completed".into(),
            planning_start_date: None,
            planning_end_date: None,
            timeline_generated_at: None,
            farm_display_name: "Farm".into(),
            total_area: 10.0,
            task_schedule_sync_state: "ready".into(),
            task_schedule_sync_error: None,
            task_schedule_sync_error_crop_id: None,
        },
        fields: vec![TaskScheduleTimelineFieldRead {
            id: 1,
            name: "F1".into(),
            crop_name: "トマト".into(),
            area_sqm: 10.0,
            field_cultivation_id: 9,
            crop_id: 1,
            cultivation_start_date: None,
            cultivation_end_date: None,
            task_options: vec![],
            schedules: vec![TaskScheduleTimelineScheduleRead {
                category: "general".into(),
                items,
            }],
        }],
        scheduled_dates: vec![],
    }
}

#[test]
fn private_plan_returns_not_found_without_reading_timeline() {
    let snapshot_calls = Arc::new(Mutex::new(0));
    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(private_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot_with_items(&[])),
        calls: snapshot_calls.clone(),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();
    assert_eq!(*output.not_found_calls.lock().unwrap(), 1);
    assert!(output.success.lock().unwrap().is_none());
    assert_eq!(*snapshot_calls.lock().unwrap(), 0);
}

#[test]
fn public_plan_returns_first_three_items_by_date_and_counts() {
    let dates = [
        ("作業D", "2026-06-10"),
        ("作業A", "2026-06-01"),
        ("作業C", "2026-06-05"),
        ("作業B", "2026-06-02"),
        ("作業E", "2026-06-15"),
    ];
    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot_with_items(&dates)),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();
    let dto = output.success.lock().unwrap().clone().expect("preview dto");
    assert_eq!(dto.total_count, 5);
    assert_eq!(dto.remaining_count, 2);
    assert_eq!(dto.task_schedule_sync_state, "ready");
    assert_eq!(
        dto.items,
        vec![
            PublicPlanTaskSchedulePreviewItem {
                scheduled_date: Some("2026-06-01".into()),
                task_name: "作業A".into(),
                crop_name: "トマト".into(),
                category: "general".into(),
            },
            PublicPlanTaskSchedulePreviewItem {
                scheduled_date: Some("2026-06-02".into()),
                task_name: "作業B".into(),
                crop_name: "トマト".into(),
                category: "general".into(),
            },
            PublicPlanTaskSchedulePreviewItem {
                scheduled_date: Some("2026-06-05".into()),
                task_name: "作業C".into(),
                crop_name: "トマト".into(),
                category: "general".into(),
            },
        ]
    );
}

#[test]
fn missing_plan_returns_not_found() {
    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Err(Box::new(RecordNotFoundError)),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot_with_items(&[])),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        99,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();
    assert_eq!(*output.not_found_calls.lock().unwrap(), 1);
}

#[test]
fn excludes_skipped_and_cancelled_items_and_sorts_deterministically_on_same_date() {
    let mut skipped = schedule_item("スキップ作業", "2026-06-01");
    skipped.id = 1;
    skipped.status = "skipped".into();

    let mut cancelled = schedule_item("キャンセル作業", "2026-06-01");
    cancelled.id = 2;
    cancelled.cancelled_at = Some("2026-05-20T00:00:00Z".into());

    let mut same_date_b = schedule_item("追肥", "2026-06-02");
    same_date_b.id = 3;

    let mut same_date_a = schedule_item("中耕", "2026-06-02");
    same_date_a.id = 4;

    let mut snapshot = snapshot_with_items(&[]);
    snapshot.fields[0].schedules[0].items = vec![skipped, cancelled, same_date_b, same_date_a];

    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();

    let dto = output.success.lock().unwrap().clone().expect("preview dto");
    assert_eq!(dto.total_count, 2);
    assert_eq!(dto.remaining_count, 0);
    assert_eq!(
        dto.items.iter().map(|i| i.task_name.as_str()).collect::<Vec<_>>(),
        vec!["中耕", "追肥"]
    );
}

#[test]
fn sorts_unscheduled_items_after_dated_tasks_in_preview() {
    let mut dated = schedule_item("日付あり", "2026-06-01");
    dated.id = 1;

    let mut unscheduled = schedule_item("未割当", "2026-06-01");
    unscheduled.id = 2;
    unscheduled.scheduled_date = None;

    let mut snapshot = snapshot_with_items(&[]);
    snapshot.fields[0].schedules[0].items = vec![unscheduled, dated];

    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();

    let dto = output.success.lock().unwrap().clone().expect("preview dto");
    assert_eq!(dto.total_count, 2);
    assert_eq!(
        dto.items.iter().map(|i| i.task_name.as_str()).collect::<Vec<_>>(),
        vec!["日付あり", "未割当"]
    );
    assert_eq!(dto.items[1].scheduled_date, None);
}

#[test]
fn public_plan_sorts_and_limits_preview_across_multiple_fields() {
    let mut snapshot = snapshot_with_items(&[("トマト作業", "2026-06-05")]);
    snapshot.fields.push(TaskScheduleTimelineFieldRead {
        id: 2,
        name: "F2".into(),
        crop_name: "キャベツ".into(),
        area_sqm: 8.0,
        field_cultivation_id: 10,
        crop_id: 2,
        cultivation_start_date: None,
        cultivation_end_date: None,
        task_options: vec![],
        schedules: vec![TaskScheduleTimelineScheduleRead {
            category: "fertilizing".into(),
            items: vec![{
                let mut item = schedule_item("追肥", "2026-06-01");
                item.id = 99;
                item
            }],
        }],
    });
    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();

    let dto = output.success.lock().unwrap().clone().expect("preview dto");
    assert_eq!(dto.total_count, 2);
    assert_eq!(dto.remaining_count, 0);
    assert_eq!(
        dto.items,
        vec![
            PublicPlanTaskSchedulePreviewItem {
                scheduled_date: Some("2026-06-01".into()),
                task_name: "追肥".into(),
                crop_name: "キャベツ".into(),
                category: "fertilizing".into(),
            },
            PublicPlanTaskSchedulePreviewItem {
                scheduled_date: Some("2026-06-05".into()),
                task_name: "トマト作業".into(),
                crop_name: "トマト".into(),
                category: "general".into(),
            },
        ]
    );
}

#[test]
fn public_plan_propagates_task_schedule_sync_state_from_snapshot() {
    let mut snapshot = snapshot_with_items(&[("作業", "2026-06-01")]);
    snapshot.plan.task_schedule_sync_state = "syncing".into();

    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Ok(snapshot),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();

    let dto = output.success.lock().unwrap().clone().expect("preview dto");
    assert_eq!(dto.task_schedule_sync_state, "syncing");
}

#[test]
fn missing_task_schedule_timeline_returns_not_found_without_success() {
    let mut output = SpyOutput {
        success: Arc::new(Mutex::new(None)),
        not_found_calls: Arc::new(Mutex::new(0)),
    };
    let plan_gateway = StubPlanGateway {
        plan: Ok(public_plan_entity()),
    };
    let snapshot_gateway = StubSnapshotGateway {
        snapshot: Err(Box::new(RecordNotFoundError)),
        calls: Arc::new(Mutex::new(0)),
    };
    let mut interactor = PublicPlanTaskSchedulePreviewInteractor::new(
        &mut output,
        42,
        &plan_gateway,
        &snapshot_gateway,
    );
    interactor.call().unwrap();
    assert_eq!(*output.not_found_calls.lock().unwrap(), 1);
    assert!(output.success.lock().unwrap().is_none());
}