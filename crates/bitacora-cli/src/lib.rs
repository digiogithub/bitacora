//! Headless Bitacora commands shared by `bitacora-cli` and the desktop binary `bitacora`
//! (ADR-037): `bitacora <command>` runs one of these, `bitacora` alone opens the window.

pub mod cmd;

use std::process::ExitCode;

use clap::Subcommand;

/// Commands available from both binaries.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Serve the MCP endpoint over HTTP.
    Serve(cmd::serve::ServeArgs),
    /// Rebuild the SQLite index from the graph.
    Reindex(cmd::reindex::ReindexArgs),
    /// Run one git sync cycle.
    Sync(cmd::sync::SyncArgs),
    /// Diagnose the environment and the graph.
    Doctor(cmd::doctor::DoctorArgs),
    /// Semantic search through Pando: status, resync, purge, search.
    Semantic(cmd::semantic::SemanticArgs),
    #[command(flatten)]
    Query(Box<cmd::query::QueryCommand>),
}

impl Command {
    /// Subcommand name (for messages and tests).
    pub fn name(&self) -> &'static str {
        match self {
            Command::Serve(_) => "serve",
            Command::Reindex(_) => "reindex",
            Command::Sync(_) => "sync",
            Command::Doctor(_) => "doctor",
            Command::Semantic(_) => "semantic",
            Command::Query(q) => q.name(),
        }
    }
}

/// Installs the crash-report panic hook (BIT-US-0111); the report path is printed on panic.
pub fn install_crash_hook(binary: &str) {
    use bitacora_runtime::crash::{CrashConfig, GraphRoots, install_panic_hook};
    let Some(data_dir) = bitacora_runtime::instance::default_dir() else {
        return;
    };
    install_panic_hook(CrashConfig {
        dir: data_dir.join("crashes"),
        log_dir: None,
        binary: binary.to_owned(),
        graphs: GraphRoots::default(),
    });
}

/// Runs `command`; `bin` prefixes error messages (`bitacora-cli`, `bitacora`).
pub fn run(bin: &str, command: Command) -> ExitCode {
    let name = command.name();
    let fail = |e: anyhow::Error| {
        eprintln!("{bin} {name}: {e:#}");
        ExitCode::FAILURE
    };
    match command {
        Command::Serve(args) => match cmd::serve::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(e),
        },
        Command::Sync(args) => match cmd::sync::run(&args) {
            Ok(o) => {
                cmd::sync::print(&o);
                if o.ok() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => fail(e),
        },
        Command::Reindex(args) => {
            match cmd::reindex::run(&args).and_then(|s| cmd::reindex::print(&s, args.graph.json)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(e),
            }
        }
        Command::Semantic(args) => match cmd::semantic::run(&args) {
            Ok(0) => ExitCode::SUCCESS,
            Ok(code) => ExitCode::from(code),
            Err(e) => fail(e),
        },
        Command::Doctor(args) => match cmd::doctor::run(&args) {
            Ok(report) => match cmd::doctor::print(&report, args.graph.json) {
                Ok(()) if report.index.healthy() => ExitCode::SUCCESS,
                Ok(()) => ExitCode::from(cmd::doctor::EXIT_UNHEALTHY),
                Err(e) => fail(e),
            },
            Err(e) => fail(e),
        },
        Command::Query(q) => match cmd::query::run(*q) {
            Ok(code) => code,
            Err(e) => fail(e),
        },
    }
}
