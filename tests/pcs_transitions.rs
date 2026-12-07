//! Wiremock coverage for `Ochami::pcs_transitions_*` +
//! `pcs_transition_*`, and the `PCSTrait` impl on `Ochami`.
//!
//! Response bodies follow the PCS OpenAPI spec wire format
//! (`src/pcs/ochami_api_docs.openapi3.json`): kebab-case task counts,
//! `POST /transitions` returning `transition_start_output`, UUID ids.

mod common;
use common::TEST_PEM;
use manta_backend_dispatcher::interfaces::pcs::PCSTrait;
use ochami_rs::Ochami;
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID_1: &str = "3f0a3d2c-8a3e-4c51-9f39-1c7b3c0e8f01";
const ID_2: &str = "7a9b1e44-2b6d-4d0e-a3c4-5e6f7a8b9c02";

fn task_counts_json() -> serde_json::Value {
  json!({
    "total": 2, "new": 0, "in-progress": 1, "failed": 0,
    "succeeded": 1, "un-supported": 0,
  })
}

/// `transitions_getID` — single transition, with tasks.
fn transition_by_id_json(id: &str, status: &str) -> serde_json::Value {
  json!({
    "transitionID": id,
    "createTime": "2026-07-14T00:00:00",
    "automaticExpirationTime": "2026-07-15T00:00:00Z",
    "transitionStatus": status,
    "operation": "Soft-Restart",
    "taskCounts": task_counts_json(),
    "tasks": [
      {
        "xname": "x1000c0s0b0n0",
        "taskStatus": "succeeded",
        "taskStatusDescription": "Transition confirmed, on",
      },
      {
        "xname": "x1000c0s0b0n1",
        "taskStatus": "in-progress",
        "taskStatusDescription": "Waiting for power off",
      },
    ],
  })
}

/// `transitions_get` — list entry, no tasks.
fn transition_list_entry_json(id: &str, status: &str) -> serde_json::Value {
  json!({
    "transitionID": id,
    "createTime": "2026-07-14T00:00:00",
    "automaticExpirationTime": "2026-07-15T00:00:00Z",
    "transitionStatus": status,
    "operation": "On",
    "taskCounts": task_counts_json(),
  })
}

#[tokio::test]
async fn pcs_transitions_get_returns_vec() {
  let server = MockServer::start().await;
  Mock::given(method("GET"))
    .and(path("/power-control/v1/transitions"))
    .and(header("authorization", "Bearer test-token"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "transitions": [
        transition_list_entry_json(ID_1, "completed"),
        transition_list_entry_json(ID_2, "in-progress"),
      ]
    })))
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let list = ochami
    .pcs_transitions_get("test-token")
    .await
    .expect("should succeed");
  assert_eq!(list.len(), 2);
  assert_eq!(list[0].transition_id, ID_1);
  assert_eq!(list[1].transition_status, "in-progress");
  assert_eq!(list[1].task_counts.in_progress, 1);
  assert!(list[0].tasks.is_empty());
}

#[tokio::test]
async fn pcs_transition_get_returns_one() {
  let server = MockServer::start().await;
  Mock::given(method("GET"))
    .and(path(format!("/power-control/v1/transitions/{ID_1}")))
    .and(header("authorization", "Bearer test-token"))
    .respond_with(
      ResponseTemplate::new(200)
        .set_body_json(transition_by_id_json(ID_1, "completed")),
    )
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let one = ochami
    .pcs_transition_get("test-token", ID_1)
    .await
    .expect("should succeed");
  assert_eq!(one.transition_id, ID_1);
  assert_eq!(one.transition_status, "completed");
  assert_eq!(one.task_counts.total, 2);
  assert_eq!(one.task_counts.succeeded, 1);
  assert_eq!(one.tasks.len(), 2);
  assert_eq!(one.tasks[1].task_status, "in-progress");
}

#[tokio::test]
async fn pcs_transition_get_rejects_non_uuid_id() {
  let server = MockServer::start().await;
  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let err = ochami
    .pcs_transition_get("test-token", "not-a-uuid")
    .await
    .expect_err("should reject non-UUID id");
  assert!(
    matches!(&err, ochami_rs::error::Error::Message(m) if m.contains("UUID")),
    "got: {err:?}"
  );
}

#[tokio::test]
async fn pcs_transition_get_surfaces_404() {
  let server = MockServer::start().await;
  Mock::given(method("GET"))
    .and(path(format!("/power-control/v1/transitions/{ID_1}")))
    .respond_with(ResponseTemplate::new(404).set_body_json(json!({
      "type": "about:blank", "title": "Not Found", "status": 404,
    })))
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let err = ochami
    .pcs_transition_get("test-token", ID_1)
    .await
    .expect_err("should fail");
  match err {
    ochami_rs::error::Error::OchamiError { status, .. } => {
      assert_eq!(status, 404)
    }
    other => panic!("expected OchamiError, got {other:?}"),
  }
}

#[tokio::test]
async fn pcs_transition_delete_returns_body() {
  let server = MockServer::start().await;
  Mock::given(method("DELETE"))
    .and(path(format!("/power-control/v1/transitions/{ID_1}")))
    .respond_with(
      ResponseTemplate::new(202)
        .set_body_json(json!({"abortStatus": "Accepted - abort initiated"})),
    )
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let body = ochami
    .pcs_transition_delete("test-token", ID_1)
    .await
    .expect("should succeed");
  assert_eq!(body["abortStatus"], json!("Accepted - abort initiated"));
}

#[tokio::test]
async fn pcs_transitions_post_creates_transition() {
  let server = MockServer::start().await;
  Mock::given(method("POST"))
    .and(path("/power-control/v1/transitions"))
    .and(header("authorization", "Bearer test-token"))
    .and(body_json(json!({
      "operation": "soft-restart",
      "location": [{"xname": "x1000c0s0b0n0"}],
    })))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "transitionID": ID_1,
      "operation": "Soft-Restart",
    })))
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let started = ochami
    .pcs_transitions_post(
      "test-token",
      "Soft-Restart",
      &["x1000c0s0b0n0".to_string()],
    )
    .await
    .expect("should succeed");
  assert_eq!(started.transition_id, ID_1);
  assert!(matches!(
    started.operation,
    ochami_rs::pcs::transitions::types::Operation::SoftRestart
  ));
}

#[tokio::test]
async fn pcs_transitions_post_rejects_invalid_operation() {
  let server = MockServer::start().await;
  // No mock — the invalid operation should error before hitting the
  // wire.
  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let err = ochami
    .pcs_transitions_post(
      "test-token",
      "not-a-valid-op",
      &["x1000c0s0b0n0".to_string()],
    )
    .await
    .expect_err("should reject invalid operation");
  match err {
    ochami_rs::error::Error::Message(m) => {
      assert!(m.contains("Operation not valid"), "got: {m}");
    }
    other => panic!("expected Error::Message, got {other:?}"),
  }
}

#[tokio::test]
async fn pcs_transitions_post_rejects_invalid_xname() {
  let server = MockServer::start().await;
  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let err = ochami
    .pcs_transitions_post("test-token", "on", &["nid001".to_string()])
    .await
    .expect_err("should reject invalid xname");
  match err {
    ochami_rs::error::Error::Message(m) => {
      assert!(m.contains("invalid xname 'nid001'"), "got: {m}");
    }
    other => panic!("expected Error::Message, got {other:?}"),
  }
}

// -------------------------------------------------------------------
// PCSTrait impl
// -------------------------------------------------------------------

#[tokio::test]
async fn pcs_trait_transitions_post_returns_start_output() {
  let server = MockServer::start().await;
  Mock::given(method("POST"))
    .and(path("/power-control/v1/transitions"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "transitionID": ID_2,
      "operation": "Force-Off",
    })))
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let started = PCSTrait::pcs_transitions_post(
    &ochami,
    "test-token",
    "force-off",
    &["x1000c0s0b0n0".to_string()],
  )
  .await
  .expect("should succeed");
  assert_eq!(started.transition_id, ID_2);
  assert!(matches!(
    started.operation,
    manta_backend_dispatcher::types::pcs::transitions::types::Operation::ForceOff
  ));
}

#[tokio::test]
async fn pcs_trait_transitions_get_returns_one_by_id() {
  let server = MockServer::start().await;
  Mock::given(method("GET"))
    .and(path(format!("/power-control/v1/transitions/{ID_1}")))
    .respond_with(
      ResponseTemplate::new(200)
        .set_body_json(transition_by_id_json(ID_1, "in-progress")),
    )
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  let one = PCSTrait::pcs_transitions_get(&ochami, "test-token", ID_1)
    .await
    .expect("should succeed");
  assert_eq!(one.transition_id, ID_1);
  assert_eq!(one.transition_status, "in-progress");
  assert_eq!(one.task_counts.in_progress, 1);
  assert_eq!(one.tasks.len(), 2);
  assert!(matches!(
    one.operation,
    manta_backend_dispatcher::types::pcs::transitions::types::Operation::SoftRestart
  ));
}

#[tokio::test]
async fn pcs_trait_transitions_get_maps_errors() {
  let server = MockServer::start().await;
  Mock::given(method("GET"))
    .and(path(format!("/power-control/v1/transitions/{ID_1}")))
    .respond_with(ResponseTemplate::new(400).set_body_json(json!({
      "title": "Bad Request", "status": 400,
    })))
    .mount(&server)
    .await;

  let ochami = Ochami::new(&server.uri(), TEST_PEM.as_bytes());
  PCSTrait::pcs_transitions_get(&ochami, "test-token", ID_1)
    .await
    .expect_err("400 should surface as an error");
}
