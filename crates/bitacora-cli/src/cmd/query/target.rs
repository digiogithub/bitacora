//! Where a query runs (ADR-037): the running Bitacora over MCP, the index in-process, or a
//! short-lived local session for writes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, bail};
use bitacora_index::{Index, IndexLocation, Indexer, IndexerOptions, OpenOptions};
use bitacora_mcp::local::{Access, LocalError, LocalOutput, LocalTools, access_of};
use bitacora_mcp::{IndexGraphReader, McpConfig, Scope, TokenStore};
use bitacora_runtime::instance::{Acquire, InstanceKind, Primary};
use bitacora_runtime::{McpOptions, RuntimeConfig, Session};
use serde_json::Value;

use super::QueryOpts;
use super::client::{ConnectError, McpClient};

/// Outcome of one tool call: transport/setup errors are the outer `Err`.
pub type Outcome = anyhow::Result<Result<LocalOutput, LocalError>>;

/// Time budget of the local write session's shutdown.
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(15);

/// Graph folder: `--graph` / `BITACORA_GRAPH`, else the newest existing entry of the desktop
/// app's recent graphs.
pub fn resolve_graph(explicit: Option<&Path>) -> anyhow::Result<PathBuf> {
    let path = match explicit {
        Some(p) => p.to_path_buf(),
        None => recent_graph().context(
            "no graph given: pass --graph, set BITACORA_GRAPH or open a graph in the desktop app",
        )?,
    };
    path.canonicalize()
        .with_context(|| format!("graph folder {}", path.display()))
}

/// Most recent graph of the desktop app (`recent-graphs.json` in its config directory).
pub fn recent_graph() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("es", "Digio", "Bitacora")?;
    recent_graph_in(&dirs.config_dir().join("recent-graphs.json"))
}

/// First existing folder listed in a `recent-graphs.json` file.
pub fn recent_graph_in(file: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(file).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v["graphs"]
        .as_array()?
        .iter()
        .filter_map(|g| g["path"].as_str())
        .map(PathBuf::from)
        .find(|p| p.is_dir())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    a == b
}

fn instance_dir(opts: &QueryOpts) -> anyhow::Result<PathBuf> {
    match &opts.instance_dir {
        Some(d) => Ok(d.clone()),
        None => bitacora_runtime::instance::default_dir()
            .context("cannot determine the data directory for the instance lock"),
    }
}

/// Runs `tool` with `args` on the best available target.
pub fn call(opts: &QueryOpts, tool: &str, args: Value) -> Outcome {
    let access = access_of(tool);
    if !opts.local
        && let Some(token) = opts.token.as_deref().filter(|t| !t.trim().is_empty())
    {
        match McpClient::connect(&opts.endpoint, token) {
            Ok(mut client) => {
                let served = match client.call("get_graph_info", Value::Null)? {
                    Ok(info) => info.value["path"].as_str().map(PathBuf::from),
                    Err(e) => bail!("cannot read the served graph: {e}"),
                };
                let matches = match (&opts.graph, &served) {
                    (None, _) | (_, None) => true,
                    (Some(want), Some(have)) => same_path(want, have),
                };
                if matches {
                    return client.call(tool, args);
                }
                if access != Access::Read {
                    bail!(
                        "the running Bitacora serves {}, not {}: open that graph there to edit it",
                        served.map(|p| p.display().to_string()).unwrap_or_default(),
                        opts.graph
                            .as_deref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    );
                }
            }
            Err(ConnectError::Unreachable(_)) => {}
            Err(e @ ConnectError::Failed(_)) => return Err(e.into()),
        }
    }
    let graph = resolve_graph(opts.graph.as_deref())?;
    let dir = instance_dir(opts)?;
    let probe = Primary::acquire(&dir, InstanceKind::Headless, false)?;
    match access {
        Access::Read => {
            if bitacora_mcp::local::LIVE_ONLY_TOOLS.contains(&tool) {
                bail!(
                    "`{tool}` needs a running Bitacora with semantic search: pass --token or \
                     set BITACORA_MCP_TOKEN (or use `semantic search`)"
                );
            }
            let running = matches!(probe, Acquire::Running(_));
            read_local(opts, &graph, !running, tool, args)
        }
        Access::Write | Access::Delete => {
            let guard = match probe {
                Acquire::Primary(g) => g,
                Acquire::Running(info) => {
                    let who = match info.kind {
                        InstanceKind::App => "the Bitacora desktop app",
                        InstanceKind::Headless => "a `bitacora serve` process",
                    };
                    bail!(
                        "{who} (pid {}) owns the graph: writes go through its MCP endpoint. Pass \
                         --token or set BITACORA_MCP_TOKEN with a token that has the write scope \
                         (and enable agent writes in its settings)",
                        info.pid
                    );
                }
            };
            if !opts.allow_writes {
                bail!("`{tool}` edits the graph: pass --allow-writes to run it in a local session");
            }
            if access == Access::Delete && !opts.allow_deletes {
                bail!("`{tool}` deletes or renames: pass --allow-deletes as well");
            }
            let out = write_local(opts, &graph, access, tool, args);
            drop(guard);
            out
        }
    }
}

/// Opens (and, when nobody owns the graph, reconciles) the index, then runs a read tool.
fn read_local(opts: &QueryOpts, graph: &Path, reconcile: bool, tool: &str, args: Value) -> Outcome {
    let location = match &opts.data_dir {
        Some(dir) => IndexLocation::in_data_dir(dir, graph),
        None => IndexLocation::for_graph(graph),
    }
    .context("cannot locate the index")?;
    let fresh = !location.db_path().exists();
    let config = super::super::load_config(graph);
    let index = Index::open(location, OpenOptions::for_config(graph, &config))
        .context("opening the index")?;
    if reconcile || fresh {
        let indexer = Indexer::start(&index, IndexerOptions::new(graph, config))
            .context("starting the indexer")?;
        indexer.reconcile().context("updating the index")?;
        indexer.shutdown();
    }
    let name = graph.file_name().map_or_else(
        || graph.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let reader = IndexGraphReader::new(&index, graph, name);
    Ok(LocalTools::new(Arc::new(reader)).call(tool, args))
}

/// Opens a runtime session with MCP on an ephemeral loopback port and a throwaway token, so the
/// write runs through the single-writer queue with audit and undo, then shuts it down.
fn write_local(opts: &QueryOpts, graph: &Path, access: Access, tool: &str, args: Value) -> Outcome {
    let tmp = tempfile::Builder::new()
        .prefix("bitacora-cli-")
        .tempdir()
        .context("creating a temp directory")?;
    let token_path = tmp.path().join("mcp-tokens.json");
    let scopes: &[Scope] = if access == Access::Delete {
        &[Scope::Read, Scope::Write, Scope::Delete]
    } else {
        &[Scope::Read, Scope::Write]
    };
    let token = TokenStore::load_or_init_with(&token_path, None)
        .and_then(|s| s.create("bitacora-cli", scopes))
        .context("creating the session token")?;
    let mut cfg = RuntimeConfig::new(graph);
    cfg.data_dir.clone_from(&opts.data_dir);
    cfg.watch = None;
    cfg.mcp = Some(McpOptions {
        config: McpConfig {
            port: 0,
            allow_writes: true,
            allow_deletes: access == Access::Delete,
            ..McpConfig::default()
        },
        token_path,
        secrets: None,
    });
    let session = Session::open(cfg).context("opening the graph session")?;
    let result = (|| {
        let endpoint = session
            .mcp_endpoint()
            .context("the local session has no MCP endpoint")?;
        let mut client = McpClient::connect(&endpoint, &token).map_err(anyhow::Error::from)?;
        client.call(tool, args)
    })();
    let report = session.shutdown(SHUTDOWN_BUDGET);
    if !report.is_clean() {
        eprintln!("warning: unclean shutdown: {report:?}");
    }
    drop(tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_graph_picks_the_first_existing_folder() {
        let tmp = std::env::temp_dir().join(format!("bitacora-recent-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("g2")).expect("mkdir");
        let file = tmp.join("recent-graphs.json");
        let json = serde_json::json!({"graphs": [
            {"path": tmp.join("gone")}, {"path": tmp.join("g2")}
        ]});
        std::fs::write(&file, json.to_string()).expect("write");
        assert_eq!(recent_graph_in(&file), Some(tmp.join("g2")));
        assert_eq!(recent_graph_in(&tmp.join("missing.json")), None);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
