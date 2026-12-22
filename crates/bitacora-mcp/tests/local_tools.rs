#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! In-process tool dispatch (`bitacora_mcp::local`, ADR-037): the catalog matches the server and
//! read tools answer from a real index without HTTP.

use std::sync::Arc;

use bitacora_index::{Index, IndexLocation, Indexer, IndexerOptions, OpenOptions};
use bitacora_mcp::IndexGraphReader;
use bitacora_mcp::local::{Access, LocalTools, access_of, catalog};
use serde_json::json;

fn tools() -> (tempfile::TempDir, LocalTools) {
    let tmp = tempfile::tempdir().expect("tmp");
    let graph = tmp.path().join("graph");
    std::fs::create_dir_all(graph.join("pages")).expect("mkdir");
    std::fs::write(
        graph.join("pages/Work.md"),
        "- TODO [#A] write report #urgent\n  SCHEDULED: <2026-10-06 Tue>\n\
         - DONE shipped\n- Project [[urgent]]\n  - TODO nested\n  DEADLINE: <2026-11-01 Sun>\n",
    )
    .expect("write");
    let config = bitacora_config::EffectiveConfig::load(&graph, None);
    let loc = IndexLocation::in_data_dir(&tmp.path().join("data"), &graph).expect("loc");
    let index = Index::open(loc, OpenOptions::for_config(&graph, &config)).expect("index");
    let indexer = Indexer::start(&index, IndexerOptions::new(&graph, config)).expect("indexer");
    indexer.reconcile().expect("reconcile");
    indexer.shutdown();
    let reader = IndexGraphReader::new(&index, &graph, "demo");
    (tmp, LocalTools::new(Arc::new(reader)))
}

#[test]
fn catalog_lists_every_tool_with_its_access() {
    let all = catalog();
    let names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
    for want in [
        "search",
        "tasks",
        "query",
        "append_block",
        "delete_page",
        "ping",
    ] {
        assert!(names.contains(&want), "missing {want}: {names:?}");
    }
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    assert_eq!(access_of("append_block"), Access::Write);
    assert_eq!(access_of("delete_page"), Access::Delete);
    assert_eq!(access_of("tasks"), Access::Read);
    let tasks = all.iter().find(|t| t.name == "tasks").expect("tasks");
    assert!(
        tasks.input_schema["properties"]["tag"].is_object(),
        "{}",
        tasks.input_schema
    );
    assert!(LocalTools::supports("tasks"));
    assert!(!LocalTools::supports("append_block"));
    assert!(!LocalTools::supports("semantic_search"));
}

#[test]
fn read_tools_answer_in_process() {
    let (_tmp, t) = tools();
    let out = t
        .call("tasks", json!({"tag": "urgent", "status": ["TODO"]}))
        .expect("tasks");
    assert_eq!(out.value["tasks"].as_array().expect("array").len(), 2);
    assert!(out.markdown.contains("2 task(s)"), "{}", out.markdown);
    let out = t
        .call("tasks", json!({"deadline_after": "2026-10-31"}))
        .expect("tasks");
    assert_eq!(out.value["tasks"].as_array().expect("array").len(), 1);
    let out = t
        .call(
            "tasks",
            json!({"due_before": "2026-10-06", "status": ["TODO"]}),
        )
        .expect("tasks");
    assert_eq!(out.value["tasks"].as_array().expect("array").len(), 1);
    let out = t
        .call("tasks", json!({"due_after": "2026-10-07"}))
        .expect("tasks");
    assert_eq!(out.value["tasks"][0]["deadline"], "2026-11-01");
    let out = t
        .call("search", json!({"query": "report"}))
        .expect("search");
    assert!(!out.value["hits"].as_array().expect("hits").is_empty());
    let info = t
        .call("get_graph_info", serde_json::Value::Null)
        .expect("info");
    assert_eq!(info.value["name"], "demo");
    assert_eq!(t.call("ping", json!({})).expect("ping").markdown, "pong");
}

#[test]
fn errors_carry_mcp_codes() {
    let (_tmp, t) = tools();
    let e = t
        .call("tasks", json!({"priority": "Z"}))
        .expect_err("bad priority");
    assert_eq!(e.code, "INVALID_ARGUMENT");
    let e = t
        .call("tasks", json!({"bogus": 1, "limit": "x"}))
        .expect_err("bad args");
    assert_eq!(e.code, "INVALID_ARGUMENT");
    assert_eq!(
        t.call("append_block", json!({})).expect_err("write").code,
        "READ_ONLY"
    );
    assert_eq!(
        t.call("nope", json!({})).expect_err("unknown").code,
        "NOT_FOUND"
    );
    assert_eq!(
        t.call("semantic_search", json!({"query": "x"}))
            .expect_err("live")
            .code,
        "NOT_SUPPORTED"
    );
    assert_eq!(e_value_code(&t), "NOT_FOUND");
}

fn e_value_code(t: &LocalTools) -> String {
    let e = t
        .call("get_page", json!({"name": "missing page"}))
        .expect_err("missing");
    e.to_value()["code"].as_str().unwrap_or_default().to_owned()
}
