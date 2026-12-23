//! P6 `agrr-server` — strangler edge (Axum).

pub mod account;
pub mod adapters;
pub mod add_crop_support;
pub mod adjust_weather_prediction;
pub mod ai_api;
pub mod api_error;
mod api_key_hash_backfill;
pub mod api_keys;
pub mod auth;
pub mod auth_api;
pub mod auth_return_to;
pub mod auth_test;
pub mod backdoor;
pub mod blocking;
pub mod builtin_generation_deprecation;
pub mod cable;
pub mod cable_subscription_auth;
pub mod contact_message_rate_limit;
pub mod contact_message_turnstile;
pub mod contact_messages;
pub mod cultivation_plan_optimize;
pub mod cultivation_plan_weather_load;
pub mod cultivation_plans;
pub mod cultivation_plans_mutations;
pub mod daemon_wakeup;
pub mod deletion_undo;
pub mod entry_schedule;
pub mod fallback;
pub mod farm_weather_fetch;
pub mod farm_weather_fetch_locks;
pub mod fertilize_ai_adapters;
pub mod field_cultivation_climate;
pub mod field_cultivations;
pub mod internal_farms;
pub mod jobs;
pub mod locale_catalog;
pub mod locale_translator;
pub mod masters_agricultural_tasks;
pub mod masters_auth;
pub mod masters_crop_agricultural_tasks;
pub mod masters_crop_context;
pub mod masters_crop_pesticides;
pub mod masters_crop_pests;
pub mod masters_crop_requirements;
pub mod masters_crop_setup_proposal;
pub mod masters_crop_stages;
pub mod masters_crop_task_schedule_blueprints;
pub mod masters_crops;
pub mod masters_farm_temperature_chart;
pub mod masters_farms;
pub mod masters_fertilizes;
pub mod masters_fields;
pub mod masters_interaction_rules;
pub mod masters_json;
pub mod masters_pesticides;
pub mod masters_pests;
pub mod masters_rate_limit;
pub mod masters_routes;
pub mod optimization_chain_phase;
pub mod optimization_chain_run;
mod optimization_chain_telemetry;
pub mod optimization_job_chain;
pub mod organizations;
pub mod personal_organization;
pub mod pest_ai_adapters;
pub mod plan_allocation_adjust_debug_dump;
pub mod plan_allocation_candidates;
pub mod plan_optimization_chain_locks;
pub mod plan_task_schedule_regen_locks;
pub mod plan_variance_learning;
pub mod plan_vs_actual;
pub mod plan_vs_actual_json;
pub mod plans;
pub mod public_plan_save;
pub mod public_plan_session;
pub mod public_plan_task_schedule_preview_json;
pub mod public_plans;
pub mod request_locale;
pub mod routes;
pub mod runtime_env;
pub mod scheduler_weather_update;
pub mod security_audit_log;
pub mod security_headers;
pub mod session_auth;
pub mod state;
pub mod task_schedule_generation;
pub mod task_schedule_timeline_json;
pub mod task_schedules;
pub mod telemetry;
#[cfg(test)]
mod test_support;
pub mod variance_portfolio;
pub mod weather_prediction_anchors;
pub mod weather_reschedule_proposals;
pub mod work_hub;
pub mod work_record_climate_snapshot;
pub mod work_record_photos;
pub mod work_records;
pub mod workbench_payload;

use axum::http::{HeaderValue, Method};
use axum::{routing::get, Router};
use state::AppState;
use std::net::SocketAddr;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowHeaders, CorsLayer};
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tower_http::CompressionLevel;
use tracing::Level;

fn spawn_startup_backfill<F>(state: AppState, name: &'static str, run: F)
where
    F: FnOnce(&AppState) + Send + 'static,
{
    tokio::spawn(async move {
        if let Err(err) = crate::jobs::run_blocking_in_span(move || run(&state)).await {
            tracing::error!(error = %err, backfill = name, "startup backfill panicked");
        }
    });
}

pub async fn run_http_server() {
    runtime_env::ensure_default_runtime_env();
    runtime_env::validate_runtime_env_for_startup();

    telemetry::init();

    if let Err(message) = agrr_adapters_sqlite::validate_weather_storage_config() {
        panic!("weather storage configuration invalid: {message}");
    }

    let state = AppState::from_env();

    spawn_startup_backfill(
        state.clone(),
        "pending farm weather backfill",
        |startup_state| {
            farm_weather_fetch::run_pending_farm_weather_backfill(startup_state);
        },
    );
    spawn_startup_backfill(
        state.clone(),
        "personal organization backfill",
        |org_backfill_state| {
            personal_organization::run_personal_organization_backfill(org_backfill_state);
        },
    );
    spawn_startup_backfill(
        state.clone(),
        "api key hash backfill",
        |api_key_backfill_state| {
            api_key_hash_backfill::run_api_key_hash_backfill(api_key_backfill_state);
        },
    );

    let app = build_app(state);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!("agrr-server listening on {addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind");
    axum::serve(listener, app).await.expect("serve");
}

fn http_compression_layer() -> CompressionLayer {
    // Precise(4): Brotli quality 4 (avoids default quality 11 CPU spike on 2 vCPU) and Gzip level 4.
    CompressionLayer::new().quality(CompressionLevel::Precise(4))
}

pub fn build_app(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
            Method::HEAD,
        ])
        .allow_headers(AllowHeaders::mirror_request())
        .allow_origin(parse_cors_origins());

    let http_routes = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/up", get(|| async { "ok" }))
        .merge(auth::routes())
        .merge(auth_api::routes())
        .merge(plans::routes())
        .merge(task_schedules::routes())
        .merge(plan_vs_actual::routes())
        .merge(plan_variance_learning::routes())
        .merge(weather_reschedule_proposals::routes())
        .merge(work_records::routes())
        .merge(work_record_photos::routes())
        .merge(work_hub::routes())
        .merge(variance_portfolio::routes())
        .merge(cultivation_plans::routes())
        .merge(cultivation_plans_mutations::mutation_routes())
        .merge(field_cultivations::routes())
        .merge(field_cultivations::public_routes())
        .merge(field_cultivation_climate::climate_routes(true))
        .merge(public_plans::routes())
        .merge(public_plan_save::routes())
        .merge(deletion_undo::routes())
        .merge(entry_schedule::routes())
        .merge(field_cultivation_climate::climate_routes(false))
        .merge(masters_routes::routes(state.clone()))
        .merge(contact_messages::routes())
        .merge(api_keys::routes())
        .merge(account::routes())
        .merge(organizations::routes())
        .merge(auth_test::routes())
        .merge(routes::api_routes())
        .merge(internal_farms::routes())
        .merge(ai_api::routes())
        .merge(backdoor::routes::routes())
        .fallback(fallback::api_not_migrated)
        .layer(http_compression_layer());

    // Keep `/cable` WebSocket upgrade outside `CompressionLayer` so 101 responses are untouched.
    let app = Router::new()
        .merge(http_routes)
        .merge(cable::routes())
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
        .layer(cors)
        .with_state(state);
    security_headers::apply_security_headers_layer(app)
}

fn parse_cors_origins() -> Vec<HeaderValue> {
    let mut origins: Vec<String> = vec![
        "http://localhost:4200".into(),
        "http://localhost:4201".into(),
        "http://127.0.0.1:4200".into(),
        "http://127.0.0.1:4201".into(),
    ];
    if let Ok(extra) = std::env::var("CORS_ALLOWED_ORIGINS") {
        for part in extra.split(',') {
            let part = part.trim();
            if !part.is_empty() {
                origins.push(part.to_string());
            }
        }
    }
    origins.into_iter().filter_map(|o| o.parse().ok()).collect()
}

#[cfg(test)]
mod http_compression_tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use futures_util::StreamExt;
    use std::io::Read;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{
        connect_async,
        tungstenite::client::IntoClientRequest,
        tungstenite::http::header::{ACCEPT_ENCODING, SEC_WEBSOCKET_PROTOCOL},
        tungstenite::http::HeaderValue as WsHeaderValue,
    };
    use tower::util::ServiceExt;

    async fn build_test_app() -> (test_support::TestDb, Router) {
        let db = test_support::test_pool_with_plan(1);
        let pool = db.pool.clone();
        let state = tokio::task::spawn_blocking(move || test_support::test_app_state(pool))
            .await
            .expect("app state");
        (db, build_app(state))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn json_endpoint_returns_gzip_when_accepted() {
        let (_db, app) = build_test_app().await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(StatusCode::OK, response.status());
        assert_eq!(
            Some("gzip"),
            response
                .headers()
                .get(header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok())
        );
        let vary = response
            .headers()
            .get_all(header::VARY)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(",")
            .to_ascii_lowercase();
        assert!(
            vary.contains("accept-encoding"),
            "expected Vary to include accept-encoding, got: {vary}"
        );

        let compressed = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
        let mut decoded = String::new();
        decoder.read_to_string(&mut decoded).expect("gunzip");
        let json: serde_json::Value = serde_json::from_str(&decoded).expect("json");
        assert_eq!("ok", json["status"].as_str().unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn json_endpoint_returns_brotli_when_accepted() {
        let (_db, app) = build_test_app().await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .header(header::ACCEPT_ENCODING, "br")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(StatusCode::OK, response.status());
        assert_eq!(
            Some("br"),
            response
                .headers()
                .get(header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok())
        );
        let vary = response
            .headers()
            .get_all(header::VARY)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(",")
            .to_ascii_lowercase();
        assert!(
            vary.contains("accept-encoding"),
            "expected Vary to include accept-encoding, got: {vary}"
        );

        let compressed = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        let mut decoder = brotli::Decompressor::new(&compressed[..], 4096);
        let mut decoded = String::new();
        decoder.read_to_string(&mut decoded).expect("brotli decode");
        let json: serde_json::Value = serde_json::from_str(&decoded).expect("json");
        assert_eq!("ok", json["status"].as_str().unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn json_endpoint_returns_uncompressed_without_accept_encoding() {
        let (_db, app) = build_test_app().await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(StatusCode::OK, response.status());
        assert!(
            response.headers().get(header::CONTENT_ENCODING).is_none(),
            "expected no Content-Encoding without Accept-Encoding"
        );
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("plain json");
        assert_eq!("ok", json["status"].as_str().unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn small_health_and_up_responses_are_not_compressed() {
        for path in ["/up", "/health"] {
            let (_db, app) = build_test_app().await;
            let response = app
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(header::ACCEPT_ENCODING, "gzip, br")
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");

            assert_eq!(StatusCode::OK, response.status(), "path={path}");
            assert!(
                response.headers().get(header::CONTENT_ENCODING).is_none(),
                "responses under 32 bytes ({path}) must not be compressed"
            );
            let bytes = to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body bytes");
            assert_eq!(b"ok", bytes.as_ref());
        }
    }

    #[tokio::test]
    async fn image_response_is_not_compressed() {
        let payload = vec![0xABu8; 256];
        let payload_clone = payload.clone();
        let app = Router::new()
            .route(
                "/photo",
                get(move || {
                    let body = payload_clone.clone();
                    async move {
                        (
                            [(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"))],
                            body,
                        )
                    }
                }),
            )
            .layer(http_compression_layer());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/photo")
                    .header(header::ACCEPT_ENCODING, "gzip, br")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(StatusCode::OK, response.status());
        assert!(
            response.headers().get(header::CONTENT_ENCODING).is_none(),
            "image/jpeg responses must not be compressed"
        );
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        assert_eq!(payload, bytes.as_ref());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cable_websocket_upgrade_works_with_accept_encoding_gzip() {
        let db = test_support::test_pool_with_plan(1);
        let state = tokio::task::spawn_blocking(move || test_support::test_app_state(db.pool))
            .await
            .expect("app state");
        let app = build_app(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });

        let url = format!("ws://{addr}/cable");
        let mut request = url.into_client_request().expect("ws request");
        request.headers_mut().insert(
            SEC_WEBSOCKET_PROTOCOL,
            WsHeaderValue::from_static("actioncable-v1-json"),
        );
        request
            .headers_mut()
            .insert(ACCEPT_ENCODING, WsHeaderValue::from_static("gzip, br"));

        let (mut ws, response) = connect_async(request).await.expect("ws connect");
        assert!(
            response.headers().get("content-encoding").is_none(),
            "101 upgrade response must not have Content-Encoding"
        );
        let frame = ws.next().await.expect("welcome frame").expect("frame ok");
        let json: serde_json::Value =
            serde_json::from_str(&frame.into_text().expect("text")).expect("json");
        assert_eq!("welcome", json["type"].as_str().unwrap());
    }
}

#[cfg(test)]
mod startup_backfill_contract_tests {
    /// Regression guard for #1472: backfills must not block the HTTP runtime's async workers.
    #[test]
    fn startup_backfills_offload_to_blocking_pool() {
        let src = include_str!("lib.rs");
        assert!(
            src.contains("run_blocking_in_span"),
            "startup backfills must offload synchronous DB work"
        );
        for name in [
            "pending farm weather backfill",
            "personal organization backfill",
            "api key hash backfill",
        ] {
            assert!(src.contains(name), "missing startup backfill hook: {name}");
        }
    }
}
