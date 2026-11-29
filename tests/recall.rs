use ozark_wayfinder_mcp::error::WfError;
use ozark_wayfinder_mcp::mcp;
use ozark_wayfinder_mcp::settings::Settings;
use ozark_wayfinder_mcp::tools;
use serde_json::{json, Map, Value};

fn fixture() -> (tempfile::TempDir, Settings) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    std::fs::create_dir_all(root.join("curated")).unwrap();
    std::fs::create_dir_all(root.join("imports")).unwrap();
    std::fs::write(
        root.join("curated/alpha.md"),
        "# Note\n\nalpha bravo retrieval test line.\nsecond alpha line.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("imports/bulk.md"),
        "# Note\n\nalpha bulk import line.\n",
    )
    .unwrap();
    let settings = Settings {
        vault_root: root,
        enable_checkpoint: true,
        checkpoint_profile_id: "fixture".into(),
        ..Settings::default()
    }
    .validate()
    .unwrap();
    (dir, settings)
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[test]
fn recall_ranks_curated_first_and_cites_lines() {
    let (_dir, settings) = fixture();
    let out = tools::recall(&settings, &args(json!({"query": "alpha"}))).unwrap();
    let results = out["results"].as_array().unwrap();
    assert!(results.len() >= 2);
    assert_eq!(results[0]["path"], "curated/alpha.md");
    assert_eq!(results[0]["tier"], "curated");
    let citations: Vec<_> = results
        .iter()
        .map(|r| r["citation"].as_str().unwrap())
        .collect();
    assert!(citations.iter().any(|c| *c == "curated/alpha.md:3"));
    let bulk = results
        .iter()
        .position(|r| r["path"] == "imports/bulk.md")
        .unwrap();
    let any_import_before = results[..bulk]
        .iter()
        .any(|r| r["path"] == "imports/bulk.md");
    assert!(!any_import_before);
}

#[test]
fn recall_limit_and_validation() {
    let (_dir, settings) = fixture();
    let out = tools::recall(&settings, &args(json!({"query": "alpha", "limit": 1}))).unwrap();
    assert_eq!(out["results"].as_array().unwrap().len(), 1);
    let err = tools::recall(&settings, &args(json!({"query": ""}))).unwrap_err();
    assert!(matches!(err, WfError::InvalidInput(_)));
    let err = tools::recall(
        &settings,
        &args(json!({"query": "alpha", "filters": {"nope": "x"}})),
    )
    .unwrap_err();
    assert!(matches!(err, WfError::InvalidInput(_)));
}

#[test]
fn recall_excludes_private_roots() {
    let (dir, settings) = fixture();
    let private = dir.path().join("vault/private");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("secret.md"), "alpha private line.\n").unwrap();
    let out = tools::recall(&settings, &args(json!({"query": "alpha"}))).unwrap();
    let paths: Vec<_> = out["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert!(!paths.iter().any(|p| p.starts_with("private/")));
}

#[test]
fn open_passage_pins_revision() {
    let (_dir, settings) = fixture();
    let recalled = tools::recall(&settings, &args(json!({"query": "alpha"}))).unwrap();
    let target = recalled["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["citation"] == "curated/alpha.md:3")
        .unwrap();
    let revision = target["revision"].as_str().unwrap().to_string();
    let opened = tools::open_passage(
        &settings,
        &args(json!({"path": "curated/alpha.md", "start_line": 3, "line_count": 1,
                     "expected_revision": revision})),
    )
    .unwrap();
    assert_eq!(opened["status"], "verified");
    assert_eq!(opened["content"], "alpha bravo retrieval test line.");
    let stale = tools::open_passage(
        &settings,
        &args(json!({"path": "curated/alpha.md", "expected_revision": "0".repeat(64)})),
    )
    .unwrap();
    assert_eq!(stale["status"], "stale");
}

#[test]
fn checkpoint_previews_and_confirm_maps_to_apply() {
    let (dir, settings) = fixture();
    let out = tools::checkpoint(
        &settings,
        &args(json!({"path": "curated/new.md", "title": "New note", "summary": "Body."})),
    )
    .unwrap();
    assert_eq!(out["status"], "preview");
    assert_eq!(out["path"], "curated/new.md");
    assert!(!dir.path().join("vault/curated/new.md").exists());
    let denied = tools::checkpoint(
        &settings,
        &args(json!({"path": "curated/two.md", "title": "Two", "summary": "Body.", "confirm": true})),
    )
    .unwrap_err();
    assert!(matches!(denied, WfError::CapabilityDenied));
}

fn line(value: Value, settings: &Settings) -> Option<Value> {
    mcp::handle_line(settings, &value.to_string())
}

#[test]
fn mcp_frames_initialize_list_call_and_errors() {
    let (_dir, settings) = fixture();
    let init = line(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                          "clientInfo": {"name": "t", "version": "1"}}}),
        &settings,
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");

    let list = line(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), &settings).unwrap();
    assert!(list["result"]["tools"].to_string().contains("recall"));

    let call = line(
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
               "params": {"name": "recall", "arguments": {"query": "alpha"}}}),
        &settings,
    )
    .unwrap();
    assert_eq!(call["id"], 3);
    assert!(call["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("curated/alpha.md:3"));

    let bad = mcp::handle_line(&settings, "not json").unwrap();
    assert_eq!(bad["error"]["code"], -32700);

    let unknown = line(json!({"jsonrpc": "2.0", "id": 4, "method": "nope"}), &settings).unwrap();
    assert_eq!(unknown["error"]["code"], -32601);

    assert!(
        line(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &settings).is_none()
    );
}
