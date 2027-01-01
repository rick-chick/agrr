//! Contract test helpers (session login + SQLite seed for work_record scenarios).

use agrr_r4_contract::http::ContractClient;
use agrr_r4_contract::contract_wait::ensure_agrr_daemon_for_contract as ensure_daemon_once;
use rusqlite::params;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn empty_headers() -> HashMap<String, String> {
    HashMap::new()
}

pub fn status_and_body(response: reqwest::blocking::Response) -> (u16, String) {
    let status = response.status().as_u16();
    let body = response.text().expect("response body");
    (status, body)
}

/// Cross-user private resource access must not leak data (404 or 403).
pub fn assert_cross_user_access_denied(status: u16, body: &str) {
    assert!(
        status == 404 || status == 403,
        "expected 404 or 403 for cross-user access, got {status}: {body}"
    );
}

/// Asserts built-in generation endpoints return RFC 9745 deprecation metadata.
pub fn assert_builtin_generation_deprecated_headers(
    headers: &reqwest::header::HeaderMap,
    body: &str,
    expected_alternative_fragment: &str,
) {
    assert_eq!(
        Some("@2026-07-18"),
        headers.get("deprecation").and_then(|v| v.to_str().ok()),
        "{body}"
    );
    assert_eq!(
        Some("Sat, 18 Oct 2026 00:00:00 GMT"),
        headers.get("sunset").and_then(|v| v.to_str().ok()),
        "{body}"
    );
    let json: serde_json::Value = serde_json::from_str(body).expect("deprecated JSON");
    assert_eq!(Some(true), json.get("deprecated").and_then(|v| v.as_bool()), "{body}");
    let alternative = json["deprecation"]["alternative"]
        .as_str()
        .unwrap_or_default();
    assert!(
        alternative.contains(expected_alternative_fragment),
        "expected alternative to contain {expected_alternative_fragment}: {body}"
    );
    assert_eq!(
        Some("/docs/api/builtin-generation-sunset.md"),
        json["deprecation"]["migration_guide"].as_str(),
        "{body}"
    );
    assert_eq!(
        Some("2026-10-18"),
        json["deprecation"]["sunset"].as_str(),
        "{body}"
    );
}

/// Asserts a 4xx/5xx JSON body follows the `errors: string[]` contract (non-empty strings).
pub fn assert_api_failure_errors_array(json: &serde_json::Value, body: &str) {
    assert!(
        json.get("error").is_none(),
        "legacy error key present: {body}"
    );
    assert!(
        json.get("message").is_none(),
        "legacy message key present: {body}"
    );
    let errors = json
        .get("errors")
        .and_then(|v| v.as_array())
        .filter(|arr| !arr.is_empty())
        .expect(&format!("expected non-empty errors array: {body}"));
    for entry in errors {
        let msg = entry
            .as_str()
            .filter(|s| !s.is_empty())
            .expect(&format!("errors elements must be non-empty strings: {body}"));
        let _ = msg;
    }
}

/// Asserts `errors` contains an element equal to `expected`.
pub fn assert_api_failure_errors_include(
    json: &serde_json::Value,
    expected: &str,
    body: &str,
) {
    assert_api_failure_errors_array(json, body);
    let found = json["errors"]
        .as_array()
        .expect("errors array")
        .iter()
        .any(|v| v.as_str() == Some(expected));
    assert!(found, "expected errors to include {expected}: {body}");
}

/// Asserts some `errors` element contains `fragment` (case-sensitive substring).
pub fn assert_api_failure_errors_contain(
    json: &serde_json::Value,
    fragment: &str,
    body: &str,
) {
    assert_api_failure_errors_array(json, body);
    let found = json["errors"]
        .as_array()
        .expect("errors array")
        .iter()
        .any(|v| v.as_str().unwrap_or("").contains(fragment));
    assert!(found, "expected errors to contain {fragment}: {body}");
}

/// Asserts deprecated crop agricultural_tasks API returns 410 Gone.
pub fn assert_crop_task_template_api_removed(status: u16, body: &str) {
    assert_eq!(410, status, "{body}");
    let json: serde_json::Value = serde_json::from_str(body).expect("gone JSON");
    assert_eq!(
        json.get("error_code").and_then(|v| v.as_str()),
        Some("crop_task_template_api_removed"),
        "{body}"
    );
    assert_api_failure_errors_array(&json, body);
}

fn session_id_from_mock_login_response(response: reqwest::blocking::Response, route: &str) -> String {
    for value in response.headers().get_all("set-cookie") {
        if let Ok(raw) = value.to_str() {
            if let Some(rest) = raw.split("session_id=").nth(1) {
                let session_id = rest.split(';').next().unwrap_or(rest);
                return session_id.to_string();
            }
        }
    }
    panic!(
        "session_id cookie missing from {route} (status {})",
        response.status()
    );
}

pub fn developer_session_id(client: &ContractClient) -> String {
    let response = client.get("/auth/test/developer", None, &empty_headers());
    session_id_from_mock_login_response(response, "/auth/test/developer")
}

/// Non-admin mock user (`/auth/test/mock_login_as/farmer`).
pub fn farmer_session_id(client: &ContractClient) -> String {
    let response = client.get("/auth/test/mock_login_as/farmer", None, &empty_headers());
    session_id_from_mock_login_response(response, "/auth/test/mock_login_as/farmer")
}

/// Non-admin mock user (`/auth/test/mock_login_as/researcher`).
pub fn researcher_session_id(client: &ContractClient) -> String {
    let response = client.get("/auth/test/mock_login_as/researcher", None, &empty_headers());
    session_id_from_mock_login_response(response, "/auth/test/mock_login_as/researcher")
}

/// Dedicated mock user for api_key generate/regenerate contract tests (parallel-safe).
pub fn contract_api_session_id(client: &ContractClient) -> String {
    let response = client.get("/auth/test/mock_login_as/contract_api", None, &empty_headers());
    session_id_from_mock_login_response(response, "/auth/test/mock_login_as/contract_api")
}

pub fn user_id_for_session(client: &ContractClient, session_id: &str) -> i64 {
    let (status, body) = status_and_body(client.get("/api/v1/auth/me", Some(session_id), &empty_headers()));
    assert_eq!(200, status, "{body}");
    let json: serde_json::Value = serde_json::from_str(&body).expect("auth me JSON");
    json["user"]["id"]
        .as_i64()
        .expect("user id in /api/v1/auth/me response")
}

/// Set `users.api_key_scopes` JSON for contract tests (scope enforcement).
pub fn set_user_api_key_scopes(user_id: i64, scopes_json: &str) {
    let conn = contract_sqlite_conn();
    conn.execute(
        "UPDATE users SET api_key_scopes = ?1 WHERE id = ?2",
        params![scopes_json, user_id],
    )
    .expect("set api_key_scopes");
}

pub fn api_key_from_generate_response(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .expect("api key JSON")["api_key"]
        .as_str()
        .expect("api_key")
        .to_string()
}

/// Clears stored API key credentials so `generate` issues a fresh secret (parallel contract DB).
pub fn clear_user_api_key_credentials(user_id: i64) {
    let conn = contract_sqlite_conn();
    conn.execute(
        "UPDATE users SET api_key = NULL, api_key_hash = NULL, api_key_prefix = NULL WHERE id = ?1",
        params![user_id],
    )
    .expect("clear user api key credentials");
}

/// Issues a fresh API key via regenerate (always returns the full secret).
pub fn regenerate_api_key(client: &ContractClient, session_id: &str) -> String {
    let (status, body) = status_and_body(client.post(
        "/api/v1/api_keys/regenerate",
        Some(session_id),
        &empty_headers(),
        None,
    ));
    assert_eq!(200, status, "{body}");
    api_key_from_generate_response(&body)
}

/// Frees a farm-create slot when earlier contract seeds filled the per-user non-reference limit.
pub fn ensure_farm_create_capacity_via_api(client: &ContractClient, session_id: &str) {
    const MAX_NON_REFERENCE_FARMS_PER_USER: usize = 4;
    let session_user_id = user_id_for_session(client, session_id);

    loop {
        let (status, body) =
            status_and_body(client.get("/api/v1/masters/farms", Some(session_id), &empty_headers()));
        assert_eq!(200, status, "{body}");
        let farms: Vec<serde_json::Value> = serde_json::from_str(&body).expect("farm list JSON");
        let non_reference: Vec<i64> = farms
            .iter()
            .filter(|farm| farm["is_reference"].as_bool() == Some(false))
            .filter(|farm| farm["user_id"].as_i64() == Some(session_user_id))
            .filter_map(|farm| farm["id"].as_i64())
            .collect();
        if non_reference.len() < MAX_NON_REFERENCE_FARMS_PER_USER {
            break;
        }
        let farm_id = *non_reference.iter().min().expect("farm id to delete");
        let path = format!("/api/v1/masters/farms/{farm_id}");
        let (delete_status, delete_body) =
            status_and_body(client.delete(&path, Some(session_id), &empty_headers()));
        assert_eq!(200, delete_status, "{delete_body}");
    }
}

pub struct WorkRecordPlanSeed {
    pub plan_id: i64,
    pub farm_id: i64,
    pub crop_id: i64,
    pub crop_name: String,
    pub field_cultivation_id: i64,
    pub agricultural_task_id: i64,
    pub task_schedule_item_id: i64,
}

pub struct MastersCropSeed {
    pub crop_id: i64,
}

pub struct MastersCropStagesSeed {
    pub crop_id: i64,
    pub stage_ids: Vec<i64>,
}

pub struct ReferenceCropStageSeed {
    pub crop_id: i64,
    pub stage_id: i64,
}

/// Seeds a reference crop with one stage for masters edit-authorization contract tests.
pub fn seed_reference_crop_with_stage() -> ReferenceCropStageSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let crop_name = format!("Contract Reference Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (NULL, ?1, 'Ref', 1, datetime('now'), datetime('now'))",
        params![crop_name],
    )
    .expect("insert reference crop");
    let crop_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, 'Ref Stage', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert reference crop stage");
    ReferenceCropStageSeed {
        crop_id,
        stage_id: conn.last_insert_rowid(),
    }
}

pub struct MastersCropStagesBlueprintSeed {
    pub crop_id: i64,
    pub stage_ids: Vec<i64>,
    pub blueprint_ids: Vec<i64>,
}

pub struct MastersCropBlueprintCreateSeed {
    pub crop_id: i64,
    pub agricultural_task_id: i64,
}

/// Seeds a user-owned non-reference crop for masters blueprint API tests.
pub fn seed_masters_crop(user_id: i64) -> MastersCropSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let crop_name = format!("Contract Blueprint Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    MastersCropSeed {
        crop_id: conn.last_insert_rowid(),
    }
}

/// Seeds a user-owned crop with multiple stages for crop stage reorder API tests.
pub fn seed_masters_crop_with_stages(user_id: i64, stage_count: i64) -> MastersCropStagesSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let crop_name = format!("Contract Stage Reorder Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();
    let mut stage_ids = Vec::new();
    for order in 1..=stage_count {
        conn.execute(
            "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
             VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
            params![crop_id, format!("Stage {order}"), order],
        )
        .expect("insert crop stage");
        stage_ids.push(conn.last_insert_rowid());
    }
    MastersCropStagesSeed { crop_id, stage_ids }
}

/// Seeds a crop with two stages and one blueprint per stage order for reorder/delete linkage tests.
pub fn seed_masters_crop_with_stages_and_blueprints(
    user_id: i64,
) -> MastersCropStagesBlueprintSeed {
    let seed = seed_masters_crop_with_stages(user_id, 2);
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let mut blueprint_ids = Vec::new();

    for order in 1..=2 {
        let task_name = format!("Contract Stage Blueprint Task {order} {suffix}");
        conn.execute(
            "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
             VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
            params![task_name, user_id],
        )
        .expect("insert agricultural_task");
        let agricultural_task_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO crop_task_schedule_blueprints (
                crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
                task_type, source, priority, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 0.0, 5.0, 'field_work', 'manual', 1, datetime('now'), datetime('now'))",
            params![
                seed.crop_id,
                agricultural_task_id,
                order,
                format!("Stage {order}")
            ],
        )
        .expect("insert blueprint");
        blueprint_ids.push(conn.last_insert_rowid());
    }

    MastersCropStagesBlueprintSeed {
        crop_id: seed.crop_id,
        stage_ids: seed.stage_ids,
        blueprint_ids,
    }
}

/// Seeds crop + pending manual blueprint for blueprint create tests.
pub fn seed_masters_crop_with_manual_blueprint(user_id: i64) -> MastersCropBlueprintCreateSeed {
    let crop = seed_masters_crop(user_id);
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let task_name = format!("Contract Blueprint Task {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![task_name, user_id],
    )
    .expect("insert agricultural_task");
    let agricultural_task_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO crop_task_schedule_blueprints (
            crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
            task_type, source, priority, name, created_at, updated_at
         ) VALUES (?1, ?2, NULL, NULL, NULL, NULL, 'field_work', 'manual', 1, ?3, datetime('now'), datetime('now'))",
        params![crop.crop_id, agricultural_task_id, task_name],
    )
    .expect("insert manual blueprint");
    MastersCropBlueprintCreateSeed {
        crop_id: crop.crop_id,
        agricultural_task_id,
    }
}

static SEED_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn seed_suffix() -> String {
    let seq = SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "{}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        seq
    )
}

/// Seeds a private plan owned by `user_id` with one task schedule item.
pub fn seed_work_record_plan(user_id: i64) -> WorkRecordPlanSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Work Record Farm {suffix}");

    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, farm_name],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO fields (farm_id, user_id, name, area, daily_fixed_cost, created_at, updated_at)
         VALUES (?1, ?2, 'Contract Field', 50.0, 0, datetime('now'), datetime('now'))",
        params![farm_id, user_id],
    )
    .expect("insert field");

    let crop_name = format!("Contract Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();

    let task_name = format!("除草 {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![task_name, user_id],
    )
    .expect("insert agricultural_task");
    let agricultural_task_id = conn.last_insert_rowid();

    let plan_name = format!("Contract Work Record Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, 50.0, 'private', 2026, ?3,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![farm_id, user_id, plan_name],
    )
    .expect("insert cultivation_plan");
    let plan_id = conn.last_insert_rowid();
    let _ = conn.execute(
        "UPDATE cultivation_plans SET task_schedule_sync_state = 'ready' WHERE id = ?1",
        params![plan_id],
    );

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 50.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 50.0, 'completed', datetime('now'), datetime('now'))",
        params![plan_id, plan_field_id, plan_crop_id],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedules (
           cultivation_plan_id, field_cultivation_id, category, status, source,
           generated_at, created_at, updated_at
         ) VALUES (?1, ?2, 'general', 'active', 'agrr', datetime('now'), datetime('now'), datetime('now'))",
        params![plan_id, field_cultivation_id],
    )
    .expect("insert task_schedule");
    let task_schedule_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedule_items (
           task_schedule_id, task_type, name, source, stage_name, stage_order,
           scheduled_date, amount, amount_unit, agricultural_task_id, status,
           created_at, updated_at
         ) VALUES (
           ?1, 'field_work', '除草作業', 'agrr', '初期', 1,
           '2026-06-02', 2.5, 'kg', ?2, 'planned',
           datetime('now'), datetime('now')
         )",
        params![task_schedule_id, agricultural_task_id],
    )
    .expect("insert task_schedule_item");
    let task_schedule_item_id = conn.last_insert_rowid();

    WorkRecordPlanSeed {
        plan_id,
        farm_id,
        crop_id,
        crop_name,
        field_cultivation_id,
        agricultural_task_id,
        task_schedule_item_id,
    }
}

pub struct PublicPlanTaskSchedulePreviewSeed {
    pub plan_id: i64,
    pub crop_name: String,
}

/// Public plan with four scheduled items for task schedule preview contract tests.
pub fn seed_public_plan_task_schedule_preview(user_id: i64) -> PublicPlanTaskSchedulePreviewSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Public Preview Farm {suffix}");

    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, farm_name],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    let crop_name = format!("Contract Preview Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();

    let task_name = format!("除草 {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![task_name, user_id],
    )
    .expect("insert agricultural_task");
    let agricultural_task_id = conn.last_insert_rowid();

    let plan_name = format!("Contract Public Preview Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, 50.0, 'public', 2026, ?3,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![farm_id, user_id, plan_name],
    )
    .expect("insert cultivation_plan");
    let plan_id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE cultivation_plans SET task_schedule_sync_state = 'ready' WHERE id = ?1",
        params![plan_id],
    )
    .expect("set sync state");

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 50.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 50.0, 'completed', datetime('now'), datetime('now'))",
        params![plan_id, plan_field_id, plan_crop_id],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedules (
           cultivation_plan_id, field_cultivation_id, category, status, source,
           generated_at, created_at, updated_at
         ) VALUES (?1, ?2, 'general', 'active', 'agrr', datetime('now'), datetime('now'), datetime('now'))",
        params![plan_id, field_cultivation_id],
    )
    .expect("insert task_schedule");
    let task_schedule_id = conn.last_insert_rowid();

    for (name, scheduled_date) in [
        ("作業1", "2026-06-01"),
        ("作業2", "2026-06-02"),
        ("作業3", "2026-06-05"),
        ("作業4", "2026-06-10"),
    ] {
        conn.execute(
            "INSERT INTO task_schedule_items (
               task_schedule_id, task_type, name, source, stage_name, stage_order,
               scheduled_date, agricultural_task_id, status, created_at, updated_at
             ) VALUES (
               ?1, 'field_work', ?2, 'agrr', '初期', 1,
               ?3, ?4, 'planned', datetime('now'), datetime('now')
             )",
            params![task_schedule_id, name, scheduled_date, agricultural_task_id],
        )
        .expect("insert task_schedule_item");
    }

    PublicPlanTaskSchedulePreviewSeed {
        plan_id,
        crop_name,
    }
}

/// Inserts a user-owned fertilize row for contract tests.
pub fn insert_contract_fertilize(user_id: i64, name: &str) -> i64 {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let unique_name = format!("{} {}", name, seed_suffix());
    conn.execute(
        "INSERT INTO fertilizes (name, is_reference, user_id, created_at, updated_at)
         VALUES (?1, 0, ?2, datetime('now'), datetime('now'))",
        params![unique_name, user_id],
    )
    .expect("insert fertilize");
    conn.last_insert_rowid()
}

/// Inserts a user-owned pesticide row for contract tests (`crop_id` must exist).
pub fn insert_contract_pesticide(user_id: i64, crop_id: i64, name: &str) -> i64 {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO pests (name, is_reference, created_at, updated_at)
         VALUES (?1, 1, datetime('now'), datetime('now'))",
        params![format!("Contract Pest {suffix}")],
    )
    .expect("insert pest");
    let pest_id = conn.last_insert_rowid();
    let unique_name = format!("{} {}", name, suffix);
    conn.execute(
        "INSERT INTO pesticides (name, crop_id, pest_id, is_reference, user_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, 0, ?4, datetime('now'), datetime('now'))",
        params![unique_name, crop_id, pest_id, user_id],
    )
    .expect("insert pesticide");
    conn.last_insert_rowid()
}

/// Sets failed sync state with optional crop context for remediation links.
pub fn set_plan_task_schedule_sync_failed(
    plan_id: i64,
    sync_error: &str,
    sync_error_crop_id: Option<i64>,
) {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    conn.execute(
        "UPDATE cultivation_plans \
         SET task_schedule_sync_state = 'failed', task_schedule_sync_error = ?1, \
             task_schedule_sync_error_crop_id = ?2, updated_at = datetime('now') \
         WHERE id = ?3",
        params![sync_error, sync_error_crop_id, plan_id],
    )
    .expect("update plan sync failed state");
}

/// Sets legacy/raw sync error on an existing plan (contract tests for normalization).
pub fn set_plan_task_schedule_sync_failed_raw_error(plan_id: i64, raw_error: &str) {
    set_plan_task_schedule_sync_failed(plan_id, raw_error, None);
}

/// Removes generated schedules so contract tests can simulate failed-first-generation plans.
pub fn clear_plan_task_schedules(plan_id: i64) {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    conn.execute(
        "DELETE FROM task_schedule_items
         WHERE task_schedule_id IN (
           SELECT id FROM task_schedules WHERE cultivation_plan_id = ?1
         )",
        params![plan_id],
    )
    .expect("delete task_schedule_items");
    conn.execute(
        "DELETE FROM task_schedules WHERE cultivation_plan_id = ?1",
        params![plan_id],
    )
    .expect("delete task_schedules");
}

pub struct TaskScheduleRegenerationSeed {
    pub plan_id: i64,
    pub _field_cultivation_id: i64,
    pub agrr_item_id: i64,
    pub manual_item_id: i64,
    pub completed_item_id: i64,
    pub agricultural_task_id: i64,
}

const CONTRACT_PREDICTED_WEATHER_JSON: &str = r#"{
  "location": { "latitude": 35.0, "longitude": 139.0, "timezone": "Asia/Tokyo" },
  "data": [
    { "time": "2026-01-01T00:00:00", "temperature_2m_mean": 5.0 },
    { "time": "2026-02-01T00:00:00", "temperature_2m_mean": 8.0 },
    { "time": "2026-03-01T00:00:00", "temperature_2m_mean": 12.0 },
    { "time": "2026-04-01T00:00:00", "temperature_2m_mean": 16.0 },
    { "time": "2026-05-01T00:00:00", "temperature_2m_mean": 20.0 },
    { "time": "2026-06-01T00:00:00", "temperature_2m_mean": 24.0 }
  ]
}"#;

fn contract_sqlite_conn() -> rusqlite::Connection {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    rusqlite::Connection::open(&path).expect("open contract sqlite")
}

pub fn seed_predicted_weather_for_plan(plan_id: i64) {
    let conn = contract_sqlite_conn();
    conn.execute(
        "INSERT INTO predicted_weather_metadata \
         (scope, scope_id, prediction_start_date, prediction_end_date, target_end_date, data_end_date, generated_at) \
         VALUES ('plan', ?1, '2026-01-01', '2026-12-31', '2026-12-31', '2026-12-31', datetime('now')) \
         ON CONFLICT(scope, scope_id) DO UPDATE SET \
         prediction_start_date = excluded.prediction_start_date, \
         prediction_end_date = excluded.prediction_end_date, \
         target_end_date = excluded.target_end_date, \
         data_end_date = excluded.data_end_date, \
         generated_at = excluded.generated_at",
        params![plan_id],
    )
    .expect("upsert predicted weather metadata");

    let local_root = std::env::var("WEATHER_DATA_LOCAL_ROOT")
        .unwrap_or_else(|_| "/tmp/agrr-weather-contract".to_string());
    let object_path = format!("{local_root}/predicted_weather/plan/{plan_id}.json");
    if let Some(parent) = std::path::Path::new(&object_path).parent() {
        std::fs::create_dir_all(parent).expect("create weather mirror dir");
    }
    std::fs::write(&object_path, CONTRACT_PREDICTED_WEATHER_JSON).expect("write predicted weather");
}

pub struct EntryScheduleContractSeed {
    pub farm_id: i64,
    pub crop_id: i64,
    pub weather_location_id: i64,
}

fn contract_entry_schedule_location_weather_dates(
    conn: &rusqlite::Connection,
) -> (String, String, String, String) {
    let prediction_start: String = conn
        .query_row(
            "SELECT printf('%d-01-01', CAST(strftime('%Y', 'now') AS INTEGER))",
            [],
            |row| row.get(0),
        )
        .expect("prediction start");
    let metadata_target: String = conn
        .query_row("SELECT date('now', '+2 years', '-1 day')", [], |row| row.get(0))
        .expect("metadata target end");
    let entry_schedule_target: String = conn
        .query_row(
            "SELECT printf('%d-12-31', CAST(strftime('%Y', 'now') AS INTEGER) + 1)",
            [],
            |row| row.get(0),
        )
        .expect("entry schedule target end");
    let prediction_end = if metadata_target.as_str() >= entry_schedule_target.as_str() {
        metadata_target
    } else {
        entry_schedule_target.clone()
    };
    (prediction_start, prediction_end.clone(), entry_schedule_target, prediction_end)
}

fn contract_entry_schedule_location_weather_json(
    conn: &rusqlite::Connection,
) -> (String, String, String, String, String) {
    let (prediction_start, prediction_end, metadata_target, data_end) =
        contract_entry_schedule_location_weather_dates(conn);
    let mut stmt = conn
        .prepare(
            "WITH RECURSIVE months(m) AS (
               SELECT ?1
               UNION ALL
               SELECT date(m, '+1 month') FROM months WHERE date(m, '+1 month') <= ?2
             )
             SELECT m FROM months",
        )
        .expect("monthly weather dates");
    let month_dates: Vec<String> = stmt
        .query_map(params![prediction_start, prediction_end], |row| row.get(0))
        .expect("month rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("month date list");
    assert!(
        month_dates.len() >= 6,
        "entry schedule contract weather fixture must cover at least six months"
    );
    let mut data: Vec<serde_json::Value> = month_dates
        .iter()
        .map(|date| {
            serde_json::json!({
                "time": date,
                "temperature_2m_mean": 15.0
            })
        })
        .collect();
    let last_time = data
        .last()
        .and_then(|row| row.get("time"))
        .and_then(|value| value.as_str());
    if last_time != Some(prediction_end.as_str()) {
        data.push(serde_json::json!({
            "time": prediction_end,
            "temperature_2m_mean": 15.0,
        }));
    }
    let payload = serde_json::json!({
        "data": data,
        "prediction_start_date": prediction_start,
        "prediction_end_date": prediction_end,
        "target_end_date": metadata_target,
    });
    (
        payload["prediction_start_date"]
            .as_str()
            .expect("prediction_start_date")
            .to_string(),
        payload["prediction_end_date"]
            .as_str()
            .expect("prediction_end_date")
            .to_string(),
        payload["target_end_date"]
            .as_str()
            .expect("target_end_date")
            .to_string(),
        data_end,
        payload.to_string(),
    )
}

/// Seeds location-scoped predicted weather metadata + GCS mirror for entry schedule contracts.
pub fn seed_predicted_weather_for_location(weather_location_id: i64) {
    let conn = contract_sqlite_conn();
    let (prediction_start, prediction_end, target_end, data_end, payload_json) =
        contract_entry_schedule_location_weather_json(&conn);
    conn.execute(
        "INSERT INTO predicted_weather_metadata \
         (scope, scope_id, prediction_start_date, prediction_end_date, target_end_date, data_end_date, generated_at) \
         VALUES ('location', ?1, ?2, ?3, ?4, ?5, datetime('now')) \
         ON CONFLICT(scope, scope_id) DO UPDATE SET \
         prediction_start_date = excluded.prediction_start_date, \
         prediction_end_date = excluded.prediction_end_date, \
         target_end_date = excluded.target_end_date, \
         data_end_date = excluded.data_end_date, \
         generated_at = excluded.generated_at",
        params![
            weather_location_id,
            prediction_start,
            prediction_end,
            target_end,
            data_end
        ],
    )
    .expect("upsert location predicted weather metadata");

    let local_root = std::env::var("WEATHER_DATA_LOCAL_ROOT")
        .unwrap_or_else(|_| "/tmp/agrr-weather-contract".to_string());
    let object_path = format!("{local_root}/predicted_weather/location/{weather_location_id}.json");
    if let Some(parent) = std::path::Path::new(&object_path).parent() {
        std::fs::create_dir_all(parent).expect("create weather mirror dir");
    }
    std::fs::write(&object_path, payload_json).expect("write location predicted weather");
}

/// Seeds reference farm/crop + location weather for entry schedule public API contracts.
pub fn seed_entry_schedule_contract_assets() -> EntryScheduleContractSeed {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, elevation, timezone, created_at, updated_at)
         VALUES (35.6895, 139.6917, 40.0, 'Asia/Tokyo', datetime('now'), datetime('now'))",
        [],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();
    seed_predicted_weather_for_location(weather_location_id);

    let owner_user_id: i64 = conn
        .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |row| row.get(0))
        .expect("contract sqlite must have at least one user for reference farm seed");

    let farm_name = format!("Contract Entry Schedule Farm {suffix}");
    conn.execute(
        "INSERT INTO farms (
           user_id, name, latitude, longitude, region, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, 35.6895, 139.6917, 'jp', datetime('now'), datetime('now'), 1,
           'completed', 5, 5, ?3
         )",
        params![owner_user_id, farm_name, weather_location_id],
    )
    .expect("insert reference farm");
    let farm_id = conn.last_insert_rowid();

    let crop_name = format!("Contract Entry Schedule Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (
           user_id, name, variety, is_reference, region, cultivation_method, created_at, updated_at
         ) VALUES (
           NULL, ?1, 'V1', 1, 'jp', 'transplant', datetime('now'), datetime('now')
         )",
        params![crop_name],
    )
    .expect("insert reference crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, 'Contract Stage', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO temperature_requirements (
           crop_stage_id, base_temperature, optimal_min, optimal_max, max_temperature, created_at, updated_at
         ) VALUES (?1, 10.0, 18.0, 28.0, 35.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert temperature requirements");
    conn.execute(
        "INSERT INTO thermal_requirements (crop_stage_id, required_gdd, created_at, updated_at)
         VALUES (?1, 200.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert thermal requirements");

    EntryScheduleContractSeed {
        farm_id,
        crop_id,
        weather_location_id,
    }
}

pub struct EntryScheduleIncompleteCropSeed {
    pub farm_id: i64,
    pub crop_id: i64,
}

/// Reference crop with a stage but no thermal requirements (entry schedule crop_requirement_error).
pub fn seed_entry_schedule_crop_missing_thermal_requirement(
    farm_id: i64,
) -> EntryScheduleIncompleteCropSeed {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    let crop_name = format!("Contract Entry Schedule Incomplete Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (
           user_id, name, variety, is_reference, region, cultivation_method, created_at, updated_at
         ) VALUES (
           NULL, ?1, 'V1', 1, 'jp', 'transplant', datetime('now'), datetime('now')
         )",
        params![crop_name],
    )
    .expect("insert incomplete reference crop");
    let crop_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, 'Stage without thermal', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO temperature_requirements (
           crop_stage_id, base_temperature, optimal_min, optimal_max, max_temperature, created_at, updated_at
         ) VALUES (?1, 10.0, 18.0, 28.0, 35.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert temperature requirements");

    EntryScheduleIncompleteCropSeed { farm_id, crop_id }
}

pub struct FieldCultivationClimateContractSeed {
    pub field_cultivation_id: i64,
}

fn seed_public_field_cultivation_climate_plan(
    complete_crop_requirements: bool,
) -> FieldCultivationClimateContractSeed {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, elevation, timezone, created_at, updated_at)
         VALUES (35.6895, 139.6917, 40.0, 'Asia/Tokyo', datetime('now'), datetime('now'))",
        [],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();

    let owner_user_id: i64 = conn
        .query_row("SELECT id FROM users ORDER BY id ASC LIMIT 1", [], |row| row.get(0))
        .expect("contract sqlite must have at least one user");

    let farm_name = format!("Contract Climate Farm {suffix}");
    conn.execute(
        "INSERT INTO farms (
           user_id, name, latitude, longitude, region, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, 35.6895, 139.6917, 'jp', datetime('now'), datetime('now'), 0,
           'completed', 5, 5, ?3
         )",
        params![owner_user_id, farm_name, weather_location_id],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    let crop_name = format!("Contract Climate Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (
           user_id, name, variety, is_reference, region, area_per_unit, revenue_per_area,
           groups, created_at, updated_at
         ) VALUES (
           NULL, ?1, 'V1', 1, 'jp', 0.25, 5000.0, '[]', datetime('now'), datetime('now')
         )",
        params![crop_name],
    )
    .expect("insert reference crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, 'Contract Stage', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    if complete_crop_requirements {
        conn.execute(
            "INSERT INTO temperature_requirements (
               crop_stage_id, base_temperature, optimal_min, optimal_max, max_temperature, created_at, updated_at
             ) VALUES (?1, 10.0, 18.0, 28.0, 35.0, datetime('now'), datetime('now'))",
            params![crop_stage_id],
        )
        .expect("insert temperature requirements");
        conn.execute(
            "INSERT INTO thermal_requirements (crop_stage_id, required_gdd, created_at, updated_at)
             VALUES (?1, 200.0, datetime('now'), datetime('now'))",
            params![crop_stage_id],
        )
        .expect("insert thermal requirements");
    }

    let plan_name = format!("Contract Public Climate Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, 50.0, 'public', 2026, ?3,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![farm_id, owner_user_id, plan_name],
    )
    .expect("insert public plan");
    let plan_id = conn.last_insert_rowid();
    seed_predicted_weather_for_plan(plan_id);

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 50.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, status, start_date, completion_date, created_at, updated_at
         ) VALUES (
           ?1, ?2, ?3, 50.0, 'completed', '2026-05-01', '2026-09-30',
           datetime('now'), datetime('now')
         )",
        params![plan_id, plan_field_id, plan_crop_id],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    FieldCultivationClimateContractSeed {
        field_cultivation_id,
    }
}

/// Public plan field cultivation with complete reference crop requirements.
pub fn seed_public_field_cultivation_climate_complete() -> FieldCultivationClimateContractSeed {
    seed_public_field_cultivation_climate_plan(true)
}

/// Public plan field cultivation whose reference crop has no valid requirement stages.
pub fn seed_public_field_cultivation_climate_incomplete_crop(
) -> FieldCultivationClimateContractSeed {
    seed_public_field_cultivation_climate_plan(false)
}

/// Seeds a plan with blueprints, weather, and mixed schedule items for regeneration tests.
pub fn seed_task_schedule_regeneration_plan(user_id: i64) -> TaskScheduleRegenerationSeed {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    let farm_name = format!("Contract Regen Farm {suffix}");

    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, farm_name],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO fields (farm_id, user_id, name, area, daily_fixed_cost, created_at, updated_at)
         VALUES (?1, ?2, 'Contract Field', 50.0, 0, datetime('now'), datetime('now'))",
        params![farm_id, user_id],
    )
    .expect("insert field");

    let crop_name = format!("Contract Regen Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, area_per_unit, revenue_per_area, groups, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, 0.25, 5000.0, '[]', datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, '生育', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO temperature_requirements (crop_stage_id, base_temperature, optimal_min, optimal_max, max_temperature, created_at, updated_at)
         VALUES (?1, 10.0, 18.0, 28.0, 35.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert temperature requirements");
    conn.execute(
        "INSERT INTO thermal_requirements (crop_stage_id, required_gdd, created_at, updated_at)
         VALUES (?1, 200.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert thermal requirements");

    let task_name = format!("除草 {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![task_name, user_id],
    )
    .expect("insert agricultural_task");
    let agricultural_task_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_task_schedule_blueprints (
           crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
           task_type, source, priority, created_at, updated_at
         ) VALUES (?1, ?2, 1, '初期', 0.0, 5.0, 'field_work', 'agrr_schedule', 1, datetime('now'), datetime('now'))",
        params![crop_id, agricultural_task_id],
    )
    .expect("insert blueprint");

    let plan_name = format!("Contract Regen Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, 50.0, 'private', 2026, ?3,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![farm_id, user_id, plan_name],
    )
    .expect("insert cultivation_plan");
    let plan_id = conn.last_insert_rowid();
    let _ = conn.execute(
        "UPDATE cultivation_plans SET task_schedule_sync_state = 'ready' WHERE id = ?1",
        params![plan_id],
    );

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 50.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, start_date, completion_date, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 50.0, '2026-04-01', '2026-10-31', 'completed', datetime('now'), datetime('now'))",
        params![plan_id, plan_field_id, plan_crop_id],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedules (
           cultivation_plan_id, field_cultivation_id, category, status, source,
           generated_at, created_at, updated_at
         ) VALUES (?1, ?2, 'general', 'active', 'agrr', datetime('now'), datetime('now'), datetime('now'))",
        params![plan_id, field_cultivation_id],
    )
    .expect("insert task_schedule");
    let task_schedule_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedule_items (
           task_schedule_id, task_type, name, source, stage_name, stage_order,
           scheduled_date, gdd_trigger, agricultural_task_id, status,
           created_at, updated_at
         ) VALUES (
           ?1, 'field_work', 'agrr予定', 'agrr_schedule', '初期', 1,
           '2026-06-02', 0.0, ?2, 'planned',
           datetime('now'), datetime('now')
         )",
        params![task_schedule_id, agricultural_task_id],
    )
    .expect("insert agrr item");
    let agrr_item_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedule_items (
           task_schedule_id, task_type, name, source, scheduled_date, gdd_trigger, status,
           created_at, updated_at
         ) VALUES (
           ?1, 'field_work', '手動予定', 'manual_entry',
           '2026-06-10', 0.0, 'planned',
           datetime('now'), datetime('now')
         )",
        params![task_schedule_id],
    )
    .expect("insert manual item");
    let manual_item_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedule_items (
           task_schedule_id, task_type, name, source, stage_name, stage_order,
           scheduled_date, gdd_trigger, agricultural_task_id, status,
           created_at, updated_at
         ) VALUES (
           ?1, 'field_work', '完了予定', 'agrr_schedule', '初期', 1,
           '2026-06-03', 0.0, ?2, 'planned',
           datetime('now'), datetime('now')
         )",
        params![task_schedule_id, agricultural_task_id],
    )
    .expect("insert completed-bound item");
    let completed_item_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO work_records (
           cultivation_plan_id, field_cultivation_id, task_schedule_item_id,
           agricultural_task_id, name, task_type, actual_date, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, '完了予定', 'field_work', '2026-06-03', datetime('now'), datetime('now'))",
        params![
            plan_id,
            field_cultivation_id,
            completed_item_id,
            agricultural_task_id
        ],
    )
    .expect("insert work record");

    seed_predicted_weather_for_plan(plan_id);

    TaskScheduleRegenerationSeed {
        plan_id,
        _field_cultivation_id: field_cultivation_id,
        agrr_item_id,
        manual_item_id,
        completed_item_id,
        agricultural_task_id,
    }
}

/// Plan seeded for frost-forecast weather reschedule proposal contract tests.
pub struct WeatherRescheduleFrostForecastSeed {
    pub plan_id: i64,
    pub field_cultivation_id: i64,
    pub task_schedule_item_id: i64,
    pub proposal_id: String,
}

fn frost_forecast_predicted_weather_json(task_date: &str, next_date: &str) -> String {
    format!(
        r#"{{"location":{{"latitude":35.0,"longitude":139.0,"timezone":"Asia/Tokyo"}},"data":[
  {{"time":"{task_date}T00:00:00","temperature_2m_min":-2.0,"temperature_2m_mean":5.0}},
  {{"time":"{next_date}T00:00:00","temperature_2m_min":2.0,"temperature_2m_mean":8.0}}
]}}"#
    )
}

pub fn seed_predicted_weather_frost_forecast_for_plan(
    plan_id: i64,
    task_date: &str,
    next_date: &str,
) {
    let conn = contract_sqlite_conn();
    conn.execute(
        "INSERT INTO predicted_weather_metadata \
         (scope, scope_id, prediction_start_date, prediction_end_date, target_end_date, data_end_date, generated_at) \
         VALUES ('plan', ?1, '2026-01-01', '2026-12-31', '2026-12-31', '2026-12-31', datetime('now')) \
         ON CONFLICT(scope, scope_id) DO UPDATE SET \
         prediction_start_date = excluded.prediction_start_date, \
         prediction_end_date = excluded.prediction_end_date, \
         target_end_date = excluded.target_end_date, \
         data_end_date = excluded.data_end_date, \
         generated_at = excluded.generated_at",
        params![plan_id],
    )
    .expect("upsert predicted weather metadata");

    let local_root = std::env::var("WEATHER_DATA_LOCAL_ROOT")
        .unwrap_or_else(|_| "/tmp/agrr-weather-contract".to_string());
    let object_path = format!("{local_root}/predicted_weather/plan/{plan_id}.json");
    if let Some(parent) = std::path::Path::new(&object_path).parent() {
        std::fs::create_dir_all(parent).expect("create weather mirror dir");
    }
    let payload = frost_forecast_predicted_weather_json(task_date, next_date);
    std::fs::write(&object_path, payload).expect("write frost forecast predicted weather");
}

/// Seeds a plan that yields one frost-forecast proposal and supports adjust preview dry-run.
pub fn seed_weather_reschedule_frost_forecast_plan(user_id: i64) -> WeatherRescheduleFrostForecastSeed {
    const TASK_DATE: &str = "2026-06-01";
    const NEXT_DATE: &str = "2026-06-02";

    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    let farm_name = format!("Contract Frost Forecast Farm {suffix}");

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, elevation, timezone, created_at, updated_at)
         VALUES (35.0, 139.0, 40.0, 'Asia/Tokyo', datetime('now'), datetime('now'))",
        [],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();
    write_contract_observed_weather_gcs_fixture(weather_location_id);

    conn.execute(
        "INSERT INTO farms (
           user_id, name, latitude, longitude, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0,
           'completed', 5, 5, ?3
         )",
        params![user_id, farm_name, weather_location_id],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO fields (farm_id, user_id, name, area, daily_fixed_cost, created_at, updated_at)
         VALUES (?1, ?2, 'Contract Field', 50.0, 0, datetime('now'), datetime('now'))",
        params![farm_id, user_id],
    )
    .expect("insert field");

    let crop_name = format!("Contract Frost Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, area_per_unit, revenue_per_area, groups, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, 0.25, 5000.0, '[]', datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, '生育', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO temperature_requirements (
           crop_stage_id, base_temperature, optimal_min, optimal_max, frost_threshold, max_temperature,
           created_at, updated_at
         ) VALUES (?1, 10.0, 18.0, 28.0, 0.0, 35.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert temperature requirements");
    conn.execute(
        "INSERT INTO thermal_requirements (crop_stage_id, required_gdd, created_at, updated_at)
         VALUES (?1, 200.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert thermal requirements");

    let task_name = format!("除草 {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![task_name, user_id],
    )
    .expect("insert agricultural_task");
    let agricultural_task_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_task_schedule_blueprints (
           crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
           task_type, source, priority, created_at, updated_at
         ) VALUES (?1, ?2, 1, '初期', 0.0, 5.0, 'field_work', 'agrr_schedule', 1, datetime('now'), datetime('now'))",
        params![crop_id, agricultural_task_id],
    )
    .expect("insert blueprint");

    let plan_name = format!("Contract Frost Forecast Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, 50.0, 'private', 2026, ?3,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![farm_id, user_id, plan_name],
    )
    .expect("insert cultivation_plan");
    let plan_id = conn.last_insert_rowid();
    let _ = conn.execute(
        "UPDATE cultivation_plans SET task_schedule_sync_state = 'ready' WHERE id = ?1",
        params![plan_id],
    );

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 50.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, start_date, completion_date, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 50.0, '2026-04-01', '2026-10-31', 'completed', datetime('now'), datetime('now'))",
        params![plan_id, plan_field_id, plan_crop_id],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedules (
           cultivation_plan_id, field_cultivation_id, category, status, source,
           generated_at, created_at, updated_at
         ) VALUES (?1, ?2, 'general', 'active', 'agrr', datetime('now'), datetime('now'), datetime('now'))",
        params![plan_id, field_cultivation_id],
    )
    .expect("insert task_schedule");
    let task_schedule_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO task_schedule_items (
           task_schedule_id, task_type, name, source, stage_name, stage_order,
           scheduled_date, gdd_trigger, agricultural_task_id, status,
           created_at, updated_at
         ) VALUES (
           ?1, 'field_work', 'agrr予定', 'agrr_schedule', '初期', 1,
           ?2, 0.0, ?3, 'planned',
           datetime('now'), datetime('now')
         )",
        params![task_schedule_id, TASK_DATE, agricultural_task_id],
    )
    .expect("insert frost-bound task item");
    let task_schedule_item_id = conn.last_insert_rowid();

    seed_predicted_weather_frost_forecast_for_plan(plan_id, TASK_DATE, NEXT_DATE);

    let proposal_id = format!("frost_forecast:{field_cultivation_id}:{task_schedule_item_id}");

    WeatherRescheduleFrostForecastSeed {
        plan_id,
        field_cultivation_id,
        task_schedule_item_id,
        proposal_id,
    }
}

pub fn agrr_regeneration_contract_available() -> bool {
    let agrr_bin =
        std::env::var("AGRR_BIN_PATH").unwrap_or_else(|_| "/app/lib/core/agrr".to_string());
    std::path::Path::new(&agrr_bin).exists()
}

pub fn ensure_agrr_daemon_for_contract() {
    let agrr_bin =
        std::env::var("AGRR_BIN_PATH").unwrap_or_else(|_| "/app/lib/core/agrr".to_string());
    ensure_daemon_once(&agrr_bin, agrr_regeneration_contract_available());
}

pub fn poll_task_schedule_sync_ready(
    client: &ContractClient,
    session_id: &str,
    plan_id: i64,
) -> serde_json::Value {
    ensure_agrr_daemon_for_contract();
    let path = format!("/api/v1/plans/{plan_id}/task_schedule/regenerate");
    let (regen_status, regen_body) = status_and_body(
        client.post(&path, Some(session_id), &empty_headers(), None),
    );
    assert_eq!(200, regen_status, "{regen_body}");

    for _ in 0..120 {
        let (status, body) = status_and_body(client.get(
            &format!("/api/v1/plans/{plan_id}/task_schedule"),
            Some(session_id),
            &empty_headers(),
        ));
        assert_eq!(200, status, "{body}");
        let json: serde_json::Value = serde_json::from_str(&body).expect("task schedule JSON");
        let sync_state = json["plan"]["task_schedule_sync_state"]
            .as_str()
            .unwrap_or_default();
        if sync_state == "ready" {
            return json;
        }
        if sync_state == "failed" {
            panic!("task schedule regeneration failed: {body}");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("task schedule regeneration did not reach ready state within timeout");
}

/// Polls farm show until `weather_data_status` is `completed` (C3/C6 contract).
pub fn poll_farm_weather_completed(
    client: &ContractClient,
    session_id: &str,
    farm_id: i64,
) -> serde_json::Value {
    ensure_agrr_daemon_for_contract();
    let path = format!("/api/v1/masters/farms/{farm_id}");
    let mut last_progress = 0i64;
    for _ in 0..240 {
        let (status, body) = status_and_body(client.get(&path, Some(session_id), &empty_headers()));
        assert_eq!(200, status, "{body}");
        let json: serde_json::Value = serde_json::from_str(&body).expect("farm show JSON");
        let weather_status = json["weather_data_status"].as_str().unwrap_or_default();
        if weather_status == "completed" {
            assert_eq!(100, json["weather_data_progress"].as_i64().unwrap_or(0));
            return json;
        }
        if weather_status == "failed" {
            panic!("farm weather fetch failed: {body}");
        }
        if weather_status == "fetching" {
            let progress = json["weather_data_progress"].as_i64().unwrap_or(0);
            assert!(
                progress >= last_progress,
                "weather_data_progress should not decrease (was {last_progress}, now {progress})"
            );
            last_progress = progress;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("farm weather fetch did not reach completed within timeout");
}

fn schedule_item_ids(json: &serde_json::Value) -> Vec<i64> {
    json["fields"]
        .as_array()
        .unwrap_or(&vec![])
        .iter()
        .flat_map(|field| {
            field["schedules"]["general"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|item| item["id"].as_i64())
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn find_schedule_item<'a>(
    json: &'a serde_json::Value,
    item_id: i64,
) -> &'a serde_json::Value {
    json["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .flat_map(|field| {
            field["schedules"]["general"]
                .as_array()
                .expect("general schedules")
                .iter()
        })
        .find(|item| item["id"].as_i64() == Some(item_id))
        .unwrap_or_else(|| panic!("schedule item {item_id} missing"))
}

pub fn schedule_item_ids_from_response(json: &serde_json::Value) -> Vec<i64> {
    schedule_item_ids(json)
}

/// Runs upload_init → content PUT → upload_complete for one JPEG photo.
pub fn upload_ready_work_record_photo(
    client: &ContractClient,
    session_id: &str,
    plan_id: i64,
    record_id: i64,
) {
    let init_path = format!(
        "/api/v1/plans/{plan_id}/work_records/{record_id}/photos/upload_init"
    );
    let (init_status, init_body) = status_and_body(client.post(
        &init_path,
        Some(session_id),
        &empty_headers(),
        Some(serde_json::json!({
            "photo": { "content_type": "image/jpeg" }
        })),
    ));
    assert_eq!(201, init_status, "{init_body}");
    let init_json: serde_json::Value =
        serde_json::from_str(&init_body).expect("upload_init JSON");
    let photo_id = init_json["photo"]["id"].as_i64().expect("photo id");
    let upload_url = init_json["photo"]["upload_url"]
        .as_str()
        .expect("upload_url");

    let jpeg_bytes: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xD9];
    let (upload_status, upload_body) = status_and_body(client.put_bytes(
        upload_url,
        Some(session_id),
        &empty_headers(),
        "image/jpeg",
        &jpeg_bytes,
    ));
    assert_eq!(204, upload_status, "{upload_body}");

    let complete_path = format!(
        "/api/v1/plans/{plan_id}/work_records/{record_id}/photos/{photo_id}/upload_complete"
    );
    let (complete_status, complete_body) = status_and_body(client.post(
        &complete_path,
        Some(session_id),
        &empty_headers(),
        Some(serde_json::json!({
            "photo": { "byte_size": jpeg_bytes.len() }
        })),
    ));
    assert_eq!(200, complete_status, "{complete_body}");
}

fn write_contract_observed_weather_gcs_fixture(weather_location_id: i64) {
    let local_root = std::env::var("WEATHER_DATA_LOCAL_ROOT")
        .unwrap_or_else(|_| "/tmp/agrr-weather-contract".to_string());
    // Align GCS mirror dates with SQLite seed (`date('now', -offset days)`) so
    // temperature_chart period queries always include fixture rows.
    let conn = rusqlite::Connection::open_in_memory().expect("open in-memory sqlite for dates");
    let mut entries = Vec::new();
    for offset in 0..4 {
        let date: String = conn
            .query_row(
                "SELECT date('now', printf('-%d days', ?1))",
                params![offset],
                |row| row.get(0),
            )
            .expect("relative contract weather date");
        entries.push(format!(
            r#""{date}": {{"temperature_max": 21.0, "temperature_min": 8.0, "temperature_mean": 14.0}}"#,
        ));
    }
    let year: i32 = conn
        .query_row("SELECT CAST(strftime('%Y', 'now') AS INTEGER)", [], |row| {
            row.get(0)
        })
        .expect("current year for gcs fixture path");
    let object_path = format!("{local_root}/weather_data/{weather_location_id}/{year}.json");
    if let Some(parent) = std::path::Path::new(&object_path).parent() {
        std::fs::create_dir_all(parent).expect("create weather gcs mirror dir");
    }
    let payload = format!("{{\n      {}\n    }}", entries.join(",\n      "));
    std::fs::write(&object_path, payload).expect("write observed weather gcs fixture");
}

pub struct FarmTemperatureChartSeed {
    pub farm_id: i64,
}

/// Seeds a private farm with completed weather data for temperature chart contract tests.
pub fn seed_farm_temperature_chart_completed(user_id: i64) -> FarmTemperatureChartSeed {
    let organization_id = run_personal_organization_ensure_for_user(user_id);
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Temp Chart Farm {suffix}");

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, elevation, timezone, created_at, updated_at)
         VALUES (35.1, 139.2, 40.0, 'Asia/Tokyo', datetime('now'), datetime('now'))",
        [],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO farms (
           user_id, organization_id, name, latitude, longitude, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, ?3, 35.0, 139.0, datetime('now'), datetime('now'), 0,
           'completed', 5, 5, ?4
         )",
        params![user_id, organization_id, farm_name, weather_location_id],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();

    for offset in 0..4 {
        conn.execute(
            "INSERT INTO weather_data (
               weather_location_id, date, temperature_max, temperature_min, temperature_mean,
               created_at, updated_at
             ) VALUES (
               ?1, date('now', printf('-%d days', ?2)),
               21.0, 8.0, 14.0, datetime('now'), datetime('now')
             )",
            params![weather_location_id, offset],
        )
        .expect("insert weather_data row");
    }

    write_contract_observed_weather_gcs_fixture(weather_location_id);

    FarmTemperatureChartSeed { farm_id }
}

/// Seeds a private farm with fetching weather status (chart should return 409).
pub fn seed_farm_temperature_chart_fetching(user_id: i64) -> i64 {
    let organization_id = run_personal_organization_ensure_for_user(user_id);
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Temp Chart Fetching {suffix}");

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, created_at, updated_at)
         VALUES (35.1, 139.2, datetime('now'), datetime('now'))",
        [],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO farms (
           user_id, organization_id, name, latitude, longitude, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, ?3, 35.0, 139.0, datetime('now'), datetime('now'), 0,
           'fetching', 2, 5, ?4
         )",
        params![user_id, organization_id, farm_name, weather_location_id],
    )
    .expect("insert farm");

    conn.last_insert_rowid()
}

/// Unique coordinates with pre-seeded GCS bulk metadata so farm-create weather fetch
/// completes via cache hits (no live agrr JMA fetch required in CI).
pub struct FarmCreateWeatherCacheSeed {
    pub latitude: f64,
    pub longitude: f64,
}

fn days_in_year(year: i32) -> u32 {
    if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
        366
    } else {
        365
    }
}

fn contract_sqlite_today(conn: &rusqlite::Connection) -> String {
    conn.query_row("SELECT date('now')", [], |row| row.get(0))
        .expect("sqlite today")
}

fn contract_sqlite_dates_inclusive(
    conn: &rusqlite::Connection,
    start: &str,
    end: &str,
) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "WITH RECURSIVE days(d) AS (
               SELECT ?1
               UNION ALL
               SELECT date(d, '+1 day') FROM days WHERE d < ?2
             )
             SELECT d FROM days",
        )
        .expect("recursive date query");
    stmt.query_map(params![start, end], |row| row.get(0))
        .expect("date rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("date list")
}

fn contract_weather_day_json() -> serde_json::Value {
    serde_json::json!({
        "temperature_max": 21.0,
        "temperature_min": 8.0,
        "temperature_mean": 14.0,
    })
}

fn write_contract_weather_gcs_days(
    weather_location_id: i64,
    year: i32,
    dates: &[String],
) {
    let mut days = serde_json::Map::new();
    for date in dates {
        days.insert(date.clone(), contract_weather_day_json());
    }
    write_contract_weather_gcs_year(
        weather_location_id,
        year,
        &serde_json::to_string(&days).expect("gcs days json"),
    );
}

fn write_contract_weather_gcs_year(weather_location_id: i64, year: i32, payload: &str) {
    let local_root = std::env::var("WEATHER_DATA_LOCAL_ROOT")
        .unwrap_or_else(|_| "/tmp/agrr-weather-contract".to_string());
    let object_path = format!("{local_root}/weather_data/{weather_location_id}/{year}.json");
    if let Some(parent) = std::path::Path::new(&object_path).parent() {
        std::fs::create_dir_all(parent).expect("create weather gcs mirror dir");
    }
    std::fs::write(&object_path, payload).expect("write weather gcs year fixture");
}

pub fn seed_weather_cache_for_farm_create_completion() -> FarmCreateWeatherCacheSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let seq = SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    let latitude = 36.0 + (seq % 900) as f64 / 10_000.0;
    let longitude = 140.0 + (seq % 900) as f64 / 10_000.0;
    let today = contract_sqlite_today(&conn);
    let current_year: i32 = today[..4].parse().expect("year from today");

    conn.execute(
        "INSERT INTO weather_locations (latitude, longitude, elevation, timezone, created_at, updated_at)
         VALUES (?1, ?2, 40.0, 'Asia/Tokyo', datetime('now'), datetime('now'))",
        params![latitude, longitude],
    )
    .expect("insert weather_location");
    let weather_location_id = conn.last_insert_rowid();

    let current_year_start = format!("{current_year}-01-01");
    let current_year_days = contract_sqlite_dates_inclusive(&conn, &current_year_start, &today);
    let current_year_day_count = current_year_days.len() as i64;

    let mut years = serde_json::Map::new();
    for year in 2000..=current_year {
        let (day_count, last_date) = if year == current_year {
            (current_year_day_count, today.clone())
        } else {
            (days_in_year(year) as i64, format!("{year}-12-31"))
        };
        years.insert(
            year.to_string(),
            serde_json::json!({
                "count": day_count,
                "historical_count": day_count,
                "first_date": format!("{year}-01-01"),
                "last_date": last_date,
            }),
        );
    }
    let bulk_stats = serde_json::json!({
        "earliest_date": "2000-01-01",
        "latest_date": today,
        "years": years,
    });
    conn.execute(
        "UPDATE weather_locations
         SET bulk_earliest_date = '2000-01-01',
             bulk_latest_date = ?1,
             bulk_year_stats = ?2,
             updated_at = datetime('now')
         WHERE id = ?3",
        params![today, bulk_stats.to_string(), weather_location_id],
    )
    .expect("update weather location bulk metadata");

    write_contract_weather_gcs_days(weather_location_id, current_year, &current_year_days);

    eprintln!("seeded weather cache for farm create completion: {suffix} @ {latitude},{longitude}");
    FarmCreateWeatherCacheSeed {
        latitude,
        longitude,
    }
}

/// Seeds a user farm stuck at `pending` with coordinates (pre-#464 backfill scenario).
pub fn seed_farm_pending_weather(user_id: i64) -> i64 {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Pending Weather Farm {suffix}");

    conn.execute(
        "INSERT INTO farms (
           user_id, name, latitude, longitude, created_at, updated_at, is_reference,
           weather_data_status, weather_data_fetched_years, weather_data_total_years,
           weather_location_id
         ) VALUES (
           ?1, ?2, 35.6895, 139.6917, datetime('now'), datetime('now'), 0,
           'pending', 0, 0, NULL
         )",
        params![user_id, farm_name],
    )
    .expect("insert pending farm");

    conn.last_insert_rowid()
}

pub struct OrganizationSeed {
    pub organization_id: i64,
    pub name: String,
    pub slug: String,
    pub is_personal: bool,
}

/// Seeds an organization and owner membership for contract tests.
pub fn seed_user_organization(user_id: i64, name: &str, slug: &str, is_personal: bool) -> OrganizationSeed {
    let conn = contract_sqlite_conn();
    conn.execute(
        "INSERT INTO organizations (name, slug, is_personal, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![name, slug, if is_personal { 1 } else { 0 }],
    )
    .expect("insert organization");
    let organization_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO organization_memberships (organization_id, user_id, role, created_at, updated_at)
         VALUES (?1, ?2, 'owner', datetime('now'), datetime('now'))",
        params![organization_id, user_id],
    )
    .expect("insert organization membership");
    OrganizationSeed {
        organization_id,
        name: name.to_string(),
        slug: slug.to_string(),
        is_personal,
    }
}

/// Adds a membership row for contract tests (org must already exist).
pub fn seed_organization_membership(organization_id: i64, user_id: i64, role: &str) {
    let conn = contract_sqlite_conn();
    conn.execute(
        "INSERT INTO organization_memberships (organization_id, user_id, role, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![organization_id, user_id, role],
    )
    .expect("insert organization membership");
}

/// Runs personal org ensure + Tier 1 backfill for an existing user (issue #611).
pub fn run_personal_organization_ensure_for_user(user_id: i64) -> i64 {
    use agrr_adapters_sqlite::organization::PersonalOrganizationSqliteGateway;
    use agrr_adapters_sqlite::pool::SqlitePool;
    use agrr_domain::organization::gateways::PersonalOrganizationGateway;

    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let pool = SqlitePool::new(&path);
    let conn = contract_sqlite_conn();
    let (email, name): (String, String) = conn
        .query_row(
            "SELECT COALESCE(email, ''), COALESCE(name, '') FROM users WHERE id = ?1",
            params![user_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("user row for personal org ensure");
    let gw = PersonalOrganizationSqliteGateway::new(pool);
    gw.ensure_personal_organization(user_id, &email, &name)
        .expect("ensure personal organization")
}

/// Seeds a user-owned farm without `organization_id` (pre-backfill scenario).
pub fn seed_user_farm_without_organization(user_id: i64) -> i64 {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, format!("Pre-backfill Farm {suffix}")],
    )
    .expect("insert farm without organization_id");
    conn.last_insert_rowid()
}

/// Ensures the user has a crop that satisfies private plan create readiness.
pub fn ensure_plan_create_ready_crop(user_id: i64) {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    let crop_name = format!("Plan Create Ready Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert plan-create-ready crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
         VALUES (?1, 'Vegetative', 1, datetime('now'), datetime('now'))",
        params![crop_id],
    )
    .expect("insert plan-create-ready crop stage");
    let crop_stage_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO temperature_requirements (crop_stage_id, base_temperature, optimal_min, optimal_max, max_temperature, created_at, updated_at)
         VALUES (?1, 10.0, 18.0, 28.0, 35.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert plan-create-ready temperature requirements");
    conn.execute(
        "INSERT INTO thermal_requirements (crop_stage_id, required_gdd, created_at, updated_at)
         VALUES (?1, 200.0, datetime('now'), datetime('now'))",
        params![crop_stage_id],
    )
    .expect("insert plan-create-ready thermal requirements");

    let field_work_task = format!("Plan Create Field Work {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'field_work', datetime('now'), datetime('now'))",
        params![field_work_task, user_id],
    )
    .expect("insert plan-create-ready field work task");
    let field_work_task_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO crop_task_schedule_blueprints (
            crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
            task_type, source, priority, created_at, updated_at
         ) VALUES (?1, ?2, 1, 'Vegetative', 0.0, 5.0, 'field_work', 'manual', 1, datetime('now'), datetime('now'))",
        params![crop_id, field_work_task_id],
    )
    .expect("insert plan-create-ready field work blueprint");

    let fertilizer_task = format!("Plan Create Basal Fertilizer {suffix}");
    conn.execute(
        "INSERT INTO agricultural_tasks (name, is_reference, user_id, task_type, created_at, updated_at)
         VALUES (?1, 0, ?2, 'basal_fertilization', datetime('now'), datetime('now'))",
        params![fertilizer_task, user_id],
    )
    .expect("insert plan-create-ready fertilizer task");
    let fertilizer_task_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO crop_task_schedule_blueprints (
            crop_id, agricultural_task_id, stage_order, stage_name, gdd_trigger, gdd_tolerance,
            task_type, source, priority, created_at, updated_at
         ) VALUES (?1, ?2, 1, 'Vegetative', 0.0, 5.0, 'basal_fertilization', 'manual', 1, datetime('now'), datetime('now'))",
        params![crop_id, fertilizer_task_id],
    )
    .expect("insert plan-create-ready fertilizer blueprint");
}

/// Farm with completed weather and a valid field for POST /api/v1/plans contract seeds.
pub fn seed_plan_create_ready_farm(user_id: i64) -> i64 {
    ensure_plan_create_ready_crop(user_id);
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, weather_data_status, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, 'completed', datetime('now'), datetime('now'), 0)",
        params![user_id, format!("Plan Create Ready Farm {suffix}")],
    )
    .expect("insert plan-create-ready farm");
    let farm_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO fields (farm_id, user_id, name, area, daily_fixed_cost, created_at, updated_at)
         VALUES (?1, ?2, 'Plan Create Field', 40.0, 0, datetime('now'), datetime('now'))",
        params![farm_id, user_id],
    )
    .expect("insert plan-create-ready field");
    farm_id
}

/// Seeds a farm scoped to an organization for org-member authorization contract tests.
pub fn seed_org_scoped_farm(organization_id: i64, user_id: i64) -> i64 {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO farms (user_id, organization_id, name, latitude, longitude, region, created_at, updated_at, is_reference)
         VALUES (?1, ?2, ?3, 35.0, 139.0, 'jp', datetime('now'), datetime('now'), 0)",
        params![user_id, organization_id, format!("Org Scoped Farm {suffix}")],
    )
    .expect("insert org-scoped farm");
    conn.last_insert_rowid()
}

/// Seeds a crop scoped to an organization for org-member authorization contract tests.
pub fn seed_org_scoped_crop(organization_id: i64, user_id: i64) -> i64 {
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO crops (user_id, organization_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, organization_id, format!("Org Scoped Crop {suffix}")],
    )
    .expect("insert org-scoped crop");
    conn.last_insert_rowid()
}

/// Seeds a private cultivation plan scoped to an organization for org-member authorization contract tests.
pub fn seed_org_scoped_plan(organization_id: i64, user_id: i64) -> i64 {
    let farm_id = seed_org_scoped_farm(organization_id, user_id);
    let conn = contract_sqlite_conn();
    let suffix = seed_suffix();
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, organization_id, total_area, plan_type, plan_year, plan_name,
           planning_start_date, planning_end_date, status, created_at, updated_at
         ) VALUES (
           ?1, ?2, ?3, 50.0, 'private', 2026, ?4,
           '2026-01-01', '2026-12-31', 'completed', datetime('now'), datetime('now')
         )",
        params![
            farm_id,
            user_id,
            organization_id,
            format!("Org Scoped Plan {suffix}")
        ],
    )
    .expect("insert org-scoped cultivation_plan");
    conn.last_insert_rowid()
}

pub fn scheduler_auth_headers() -> HashMap<String, String> {
    let token = std::env::var("SCHEDULER_AUTH_TOKEN")
        .unwrap_or_else(|_| "test_scheduler_token_contract".into());
    let mut headers = HashMap::new();
    headers.insert("X-Scheduler-Token".into(), token);
    headers
}

/// Seeds a public cultivation plan for cable OptimizationChannel tests.
pub fn seed_public_cultivation_plan(user_id: i64) -> i64 {
    seed_public_cultivation_plan_with_session(user_id, None)
}

pub struct PublicPlanFieldCultivationSeed {
    pub plan_id: i64,
    pub field_cultivation_id: i64,
    pub start_date: String,
    pub completion_date: String,
}

/// Public plan with one field cultivation row (for field_cultivation PATCH contract tests).
pub fn seed_public_plan_field_cultivation(
    user_id: i64,
    session_id: Option<&str>,
) -> PublicPlanFieldCultivationSeed {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Public FC Farm {suffix}");
    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, farm_name],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();
    let plan_name = format!("Contract Public FC Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_name, status, session_id, created_at, updated_at
         ) VALUES (?1, ?2, 10.0, 'public', ?3, 'pending', ?4, datetime('now'), datetime('now'))",
        params![farm_id, user_id, plan_name, session_id],
    )
    .expect("insert public plan");
    let plan_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_fields (cultivation_plan_id, name, area, created_at, updated_at)
         VALUES (?1, 'F1', 10.0, datetime('now'), datetime('now'))",
        params![plan_id],
    )
    .expect("insert plan field");
    let plan_field_id = conn.last_insert_rowid();

    let crop_name = format!("Contract Public FC Crop {suffix}");
    conn.execute(
        "INSERT INTO crops (user_id, name, variety, is_reference, created_at, updated_at)
         VALUES (?1, ?2, 'V1', 0, datetime('now'), datetime('now'))",
        params![user_id, crop_name],
    )
    .expect("insert crop");
    let crop_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO cultivation_plan_crops (cultivation_plan_id, crop_id, name, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![plan_id, crop_id, crop_name],
    )
    .expect("insert plan crop");
    let plan_crop_id = conn.last_insert_rowid();

    let start_date = "2026-04-01".to_string();
    let completion_date = "2026-08-31".to_string();
    conn.execute(
        "INSERT INTO field_cultivations (
           cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id,
           area, status, start_date, completion_date, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 10.0, 'completed', ?4, ?5, datetime('now'), datetime('now'))",
        params![plan_id, plan_field_id, plan_crop_id, &start_date, &completion_date],
    )
    .expect("insert field_cultivation");
    let field_cultivation_id = conn.last_insert_rowid();

    PublicPlanFieldCultivationSeed {
        plan_id,
        field_cultivation_id,
        start_date,
        completion_date,
    }
}

pub fn field_cultivation_schedule_dates(
    field_cultivation_id: i64,
) -> (Option<String>, Option<String>) {
    let conn = contract_sqlite_conn();
    conn.query_row(
        "SELECT start_date, completion_date FROM field_cultivations WHERE id = ?1",
        params![field_cultivation_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .expect("field_cultivation dates")
}

pub fn seed_public_cultivation_plan_with_session(
    user_id: i64,
    session_id: Option<&str>,
) -> i64 {
    let path =
        std::env::var("AGRR_SQLITE_PATH").expect("AGRR_SQLITE_PATH must be set for contract seed");
    let conn = rusqlite::Connection::open(&path).expect("open contract sqlite");
    let suffix = seed_suffix();
    let farm_name = format!("Contract Public Cable Farm {suffix}");
    conn.execute(
        "INSERT INTO farms (user_id, name, latitude, longitude, created_at, updated_at, is_reference)
         VALUES (?1, ?2, 35.0, 139.0, datetime('now'), datetime('now'), 0)",
        params![user_id, farm_name],
    )
    .expect("insert farm");
    let farm_id = conn.last_insert_rowid();
    let plan_name = format!("Contract Public Cable Plan {suffix}");
    conn.execute(
        "INSERT INTO cultivation_plans (
           farm_id, user_id, total_area, plan_type, plan_name, status, session_id, created_at, updated_at
         ) VALUES (?1, ?2, 10.0, 'public', ?3, 'pending', ?4, datetime('now'), datetime('now'))",
        params![farm_id, user_id, plan_name, session_id],
    )
    .expect("insert public plan");
    conn.last_insert_rowid()
}

pub fn cable_ws_url() -> String {
    let http = std::env::var("RUST_CONTRACT_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8080".to_string())
        .trim_end_matches('/')
        .to_string();
    if let Some(rest) = http.strip_prefix("https://") {
        format!("wss://{rest}/cable")
    } else if let Some(rest) = http.strip_prefix("http://") {
        format!("ws://{rest}/cable")
    } else {
        format!("ws://{http}/cable")
    }
}

pub struct CableFrameOutcome {
    pub frame_type: String,
}

/// Connects to `/cable`, sends one ActionCable subscribe, returns the first post-welcome frame type.
pub async fn cable_subscribe_frame_type(
    session_id: Option<&str>,
    identifier: serde_json::Value,
) -> CableFrameOutcome {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::client::IntoClientRequest,
        tungstenite::http::header::{COOKIE, SEC_WEBSOCKET_PROTOCOL},
        tungstenite::http::HeaderValue,
        tungstenite::Message,
    };

    let url = cable_ws_url();
    let mut request = url
        .into_client_request()
        .expect("websocket request");
    request
        .headers_mut()
        .insert(SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static("actioncable-v1-json"));
    if let Some(session_id) = session_id {
        request.headers_mut().insert(
            COOKIE,
            HeaderValue::from_str(&format!("session_id={session_id}"))
                .expect("session cookie header"),
        );
    }

    let (mut ws, _) = connect_async(request).await.expect("cable websocket connect");
    let welcome = ws.next().await.expect("welcome frame").expect("welcome ok");
    let welcome_text = welcome.into_text().expect("welcome text");
    let welcome_json: serde_json::Value =
        serde_json::from_str(&welcome_text).expect("welcome json");
    assert_eq!(
        "welcome",
        welcome_json.get("type").and_then(|v| v.as_str()).unwrap_or_default(),
        "expected welcome: {welcome_text}"
    );

    let identifier_str = serde_json::to_string(&identifier).expect("identifier json");
    let subscribe = serde_json::json!({
        "command": "subscribe",
        "identifier": identifier_str
    });
    ws.send(Message::Text(subscribe.to_string().into()))
        .await
        .expect("subscribe send");

    let next = ws.next().await.expect("subscription response frame");
    let text = next.expect("subscription response ok").into_text().expect("text frame");
    let json: serde_json::Value = serde_json::from_str(&text).expect("subscription json");
    let frame_type = json
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let outcome = CableFrameOutcome { frame_type };
    let _ = ws.close(None).await;
    outcome
}
