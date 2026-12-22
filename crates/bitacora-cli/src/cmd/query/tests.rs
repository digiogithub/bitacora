#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Query mode: argument mapping, in-process reads, local write session and forwarding to a
//! running server (ADR-037).

use std::path::Path;

use bitacora_mcp::{Scope, TokenStore};
use serde_json::json;

use super::*;

fn day(s: &str) -> jiff::civil::Date {
    s.parse().expect("date")
}

#[test]
fn parses_relative_and_absolute_days() {
    let t = day("2026-12-22");
    assert_eq!(parse_day("today", t).unwrap(), "2026-12-22");
    assert_eq!(parse_day("Tomorrow", t).unwrap(), "2026-12-23");
    assert_eq!(parse_day("yesterday", t).unwrap(), "2026-12-21");
    assert_eq!(parse_day("+10d", t).unwrap(), "2027-01-01");
    assert_eq!(parse_day("-1w", t).unwrap(), "2026-12-15");
    assert_eq!(parse_day("3d", t).unwrap(), "2026-12-25");
    assert_eq!(parse_day("2026-01-05", t).unwrap(), "2026-01-05");
    assert!(parse_day("soon", t).is_err());
    assert!(parse_day("+3m", t).is_err());
}

fn tasks_cmd(args: &[&str]) -> TasksArgs {
    use clap::Parser as _;
    #[derive(clap::Parser)]
    struct W {
        #[command(subcommand)]
        c: QueryCommand,
    }
    let mut v = vec!["w", "tasks"];
    v.extend_from_slice(args);
    match W::try_parse_from(v).expect("parse").c {
        QueryCommand::Tasks(a) => a,
        _ => panic!("not tasks"),
    }
}

#[test]
fn tasks_flags_map_to_tool_arguments() {
    let t = day("2026-12-22");
    let a = tasks_args(&tasks_cmd(&["--overdue", "--tag", "work"]), t).unwrap();
    assert_eq!(
        a,
        json!({"status": OPEN, "tag": "work", "due_before": "2026-12-21"})
    );
    let a = tasks_args(&tasks_cmd(&["--upcoming", "7"]), t).unwrap();
    assert_eq!(a["due_after"], "2026-12-22");
    assert_eq!(a["due_before"], "2026-12-29");
    let a = tasks_args(&tasks_cmd(&["--done", "--scheduled-from", "-1w"]), t).unwrap();
    assert_eq!(
        a,
        json!({"status": ["DONE"], "scheduled_after": "2026-12-15"})
    );
    let a = tasks_args(
        &tasks_cmd(&[
            "--status",
            "todo,doing",
            "--deadline-to",
            "today",
            "--limit",
            "5",
        ]),
        t,
    )
    .unwrap();
    assert_eq!(
        a,
        json!({"status": ["todo", "doing"], "deadline_before": "2026-12-22", "limit": 5})
    );
    use clap::Parser as _;
    #[derive(clap::Parser)]
    struct W {
        #[command(subcommand)]
        _c: QueryCommand,
    }
    assert!(W::try_parse_from(["w", "tasks", "--open", "--done"]).is_err());
    assert!(W::try_parse_from(["w", "tasks", "--overdue", "--due-to", "today"]).is_err());
}

#[test]
fn call_validates_tool_and_arguments() {
    let opts = QueryOpts::default();
    let call = |tool: &str, args: Option<&str>| QueryCommand::Call {
        tool: tool.into(),
        args: args.map(str::to_owned),
        opts: opts.clone(),
    };
    let cmd = call("tasks", Some(r#"{"tag":"x"}"#));
    let planned = plan(&cmd).unwrap().unwrap();
    assert_eq!(planned.1, "tasks");
    assert_eq!(planned.2, json!({"tag": "x"}));
    assert_eq!(plan(&call("ping", None)).unwrap().unwrap().2, json!({}));
    assert!(plan(&call("nope", None)).is_err());
    assert!(plan(&call("tasks", Some("[1]"))).is_err());
    assert!(plan(&call("tasks", Some("{bad"))).is_err());
}

struct Fx {
    _tmp: tempfile::TempDir,
    graph: std::path::PathBuf,
    opts: QueryOpts,
}

fn fixture() -> Fx {
    let tmp = tempfile::tempdir().expect("tmp");
    let graph = tmp.path().join("graph");
    std::fs::create_dir_all(graph.join("pages")).expect("mkdir");
    std::fs::write(
        graph.join("pages/Work.md"),
        "- TODO [#A] write report #urgent\n  SCHEDULED: <2026-10-06 Tue>\n- DONE shipped\n",
    )
    .expect("write");
    let opts = QueryOpts {
        graph: Some(graph.clone()),
        data_dir: Some(tmp.path().join("data")),
        endpoint: "http://127.0.0.1:9/mcp".into(),
        instance_dir: Some(tmp.path().join("instance")),
        ..QueryOpts::default()
    };
    Fx {
        _tmp: tmp,
        graph,
        opts,
    }
}

fn tasks_of(out: &LocalOutput) -> usize {
    out.value["tasks"].as_array().map_or(0, Vec::len)
}

#[test]
fn reads_run_in_process_and_see_new_files() {
    let fx = fixture();
    let out = target::call(&fx.opts, "tasks", json!({"tag": "urgent"}))
        .unwrap()
        .unwrap();
    assert_eq!(tasks_of(&out), 1);
    // A later run reconciles the index with what changed on disk meanwhile.
    std::fs::write(fx.graph.join("pages/Home.md"), "- TODO water #urgent\n").expect("write");
    let out = target::call(&fx.opts, "tasks", json!({"tag": "urgent"}))
        .unwrap()
        .unwrap();
    assert_eq!(tasks_of(&out), 2);
    let e = target::call(&fx.opts, "get_page", json!({"name": "missing"}))
        .unwrap()
        .expect_err("missing page");
    assert_eq!(e.code, "NOT_FOUND");
    // An unreachable endpoint with a token falls back to in-process reads.
    let opts = QueryOpts {
        token: Some("bogus".into()),
        ..fx.opts.clone()
    };
    assert!(
        target::call(&opts, "get_graph_info", json!({}))
            .unwrap()
            .is_ok()
    );
}

#[test]
fn writes_need_consent_and_run_in_a_local_session() {
    let fx = fixture();
    let args = json!({"page": "Work", "content": "TODO added from the CLI"});
    let err = target::call(&fx.opts, "append_block", args.clone()).expect_err("no consent");
    assert!(format!("{err:#}").contains("--allow-writes"), "{err:#}");
    let opts = QueryOpts {
        allow_writes: true,
        ..fx.opts.clone()
    };
    let out = target::call(&opts, "append_block", args).unwrap().unwrap();
    assert!(out.value.is_object(), "{}", out.value);
    let text = std::fs::read_to_string(fx.graph.join("pages/Work.md")).expect("read");
    assert!(text.contains("- TODO added from the CLI"), "{text}");
    let err = target::call(&opts, "delete_page", json!({"name": "Work"})).expect_err("no delete");
    assert!(format!("{err:#}").contains("--allow-deletes"), "{err:#}");
    let out = target::call(&fx.opts, "tasks", json!({"status": ["TODO"]}))
        .unwrap()
        .unwrap();
    assert_eq!(tasks_of(&out), 2);
}

fn serve(fx: &Fx, writes: bool) -> (crate::cmd::serve::Running, String) {
    let token_file = fx.graph.parent().expect("parent").join("tokens.json");
    let store = TokenStore::load_or_init_with(&token_file, None).expect("store");
    let token = store
        .create("cli-test", &[Scope::Read, Scope::Write])
        .expect("token");
    drop(store);
    let running = crate::cmd::serve::start(crate::cmd::serve::ServeArgs {
        graph: fx.graph.clone(),
        port: 0,
        token_file: Some(token_file),
        data_dir: Some(fx.graph.parent().expect("parent").join("serve-data")),
        allowed_origins: Vec::new(),
        allow_writes: writes,
        allow_deletes: false,
        api: false,
        sync: false,
        pando_settings: Some(Path::new("/nonexistent/pando.json").to_path_buf()),
        branch: "main".into(),
        device: Some("test".into()),
    })
    .expect("serve");
    (running, token)
}

#[test]
fn a_token_routes_calls_through_the_running_server() {
    let fx = fixture();
    let (running, token) = serve(&fx, true);
    let opts = QueryOpts {
        token: Some(token),
        endpoint: running.endpoint(),
        graph: None,
        ..fx.opts.clone()
    };
    let out = target::call(&opts, "tasks", json!({"tag": "urgent"}))
        .unwrap()
        .unwrap();
    assert_eq!(tasks_of(&out), 1);
    // Writes go through the server's queue; no --allow-writes needed (its policy decides).
    let out = target::call(
        &opts,
        "append_block",
        json!({"page": "Work", "content": "via server"}),
    )
    .unwrap();
    assert!(out.is_ok(), "{out:?}");
    // A different graph is not served: reads fall back to the index, writes refuse.
    let other = tempfile::tempdir().expect("tmp");
    std::fs::create_dir_all(other.path().join("pages")).expect("mkdir");
    let elsewhere = QueryOpts {
        graph: Some(other.path().to_path_buf()),
        ..opts.clone()
    };
    let err = target::call(
        &elsewhere,
        "append_block",
        json!({"page": "x", "content": "y"}),
    )
    .expect_err("other graph");
    assert!(format!("{err:#}").contains("not"), "{err:#}");
    let bad = QueryOpts {
        token: Some("wrong".into()),
        ..opts.clone()
    };
    let err = target::call(&bad, "tasks", json!({})).expect_err("bad token");
    assert!(format!("{err:#}").contains("rejected"), "{err:#}");
    running.stop();
    let text = std::fs::read_to_string(fx.graph.join("pages/Work.md")).expect("read");
    assert!(text.contains("via server"), "{text}");
}
