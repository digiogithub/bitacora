//! Query mode (ADR-037): one subcommand per common MCP read tool, `tasks` with date/tag filters,
//! plus `tools` (catalog) and `call` (any tool, including writes, with JSON arguments).
//!
//! Output is the tool's Markdown rendering, or its structured JSON with `--json`. Exit codes:
//! 0 success, 1 setup/transport failure, 2 tool error (`code: message` on stderr).

pub mod client;
pub mod target;

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context as _, bail};
use bitacora_mcp::local::{LocalError, LocalOutput, catalog};
use clap::{Args, Subcommand};
use serde_json::{Map, Value, json};

/// Exit code of a tool error.
pub const EXIT_TOOL_ERROR: u8 = 2;

/// Open task markers (`--open`).
const OPEN: [&str; 5] = ["TODO", "DOING", "NOW", "LATER", "WAITING"];

/// Target and output options shared by every query command.
#[derive(Debug, Clone, Default, Args)]
pub struct QueryOpts {
    /// Graph folder [default: the graph served by a running Bitacora (with a token), else the
    /// most recent graph of the desktop app].
    #[arg(long, env = "BITACORA_GRAPH", value_name = "PATH")]
    pub graph: Option<PathBuf>,
    /// Directory holding the index (default: the platform data directory).
    #[arg(long, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,
    /// Print the structured JSON result instead of Markdown.
    #[arg(long)]
    pub json: bool,
    /// MCP token of a running Bitacora; with it every call goes through that instance (live
    /// state, writes through its queue). Without it reads use the index in-process.
    #[arg(
        long,
        env = "BITACORA_MCP_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN"
    )]
    pub token: Option<String>,
    /// MCP endpoint of the running Bitacora.
    #[arg(
        long,
        env = "BITACORA_MCP_ENDPOINT",
        default_value = "http://127.0.0.1:12316/mcp",
        value_name = "URL"
    )]
    pub endpoint: String,
    /// Never use a running Bitacora: answer from the index in-process.
    #[arg(long)]
    pub local: bool,
    /// Let write tools run in a short-lived local session when no Bitacora is running.
    #[arg(long)]
    pub allow_writes: bool,
    /// Let delete/rename tools run too (with `--allow-writes`).
    #[arg(long)]
    pub allow_deletes: bool,
    /// Instance lock directory (tests; default: the platform data directory).
    #[arg(long, env = "BITACORA_INSTANCE_DIR", hide = true)]
    pub instance_dir: Option<PathBuf>,
}

/// Query commands.
#[derive(Debug, Subcommand)]
pub enum QueryCommand {
    /// Name, path and size of the graph.
    Info {
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// Full-text search over page titles and blocks.
    Search {
        /// Search text.
        query: String,
        /// Maximum hits.
        #[arg(long)]
        limit: Option<u32>,
        /// Only `page` or `block` hits.
        #[arg(long, value_parser = ["page", "block", "all"])]
        kind: Option<String>,
        /// Only blocks of this page.
        #[arg(long)]
        page: Option<String>,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// A page as Markdown (properties, blocks and metadata).
    Page {
        /// Page name (or alias).
        name: String,
        /// Show the block tree with UUIDs instead.
        #[arg(long)]
        tree: bool,
        /// Tree depth (with `--tree`).
        #[arg(long)]
        depth: Option<u32>,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// A block by UUID.
    Block {
        /// Block UUID.
        uuid: String,
        /// Include the whole subtree.
        #[arg(long)]
        tree: bool,
        /// Include the ancestors.
        #[arg(long)]
        parents: bool,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// List pages.
    Pages {
        /// Only pages in this namespace.
        #[arg(long)]
        namespace: Option<String>,
        /// Only pages tagged with this tag (`tags::`).
        #[arg(long)]
        tag: Option<String>,
        /// Only pages modified since this day (`yyyy-mm-dd`, `today`, `-7d`, ...).
        #[arg(long, allow_hyphen_values = true)]
        modified_since: Option<String>,
        /// Include journal pages.
        #[arg(long)]
        journals: bool,
        /// Page size.
        #[arg(long)]
        limit: Option<u32>,
        /// `next_cursor` of the previous result.
        #[arg(long)]
        cursor: Option<String>,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// List journal pages, newest first.
    Journals {
        /// First day (`yyyy-mm-dd`, `today`, `-7d`, ...).
        #[arg(long, allow_hyphen_values = true)]
        from: Option<String>,
        /// Last day.
        #[arg(long, allow_hyphen_values = true)]
        to: Option<String>,
        /// Page size.
        #[arg(long)]
        limit: Option<u32>,
        /// `next_cursor` of the previous result.
        #[arg(long)]
        cursor: Option<String>,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// Today's journal page.
    Today {
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// Blocks referencing a page or a block.
    Backlinks {
        /// Page name.
        name: Option<String>,
        /// Block UUID instead of a page.
        #[arg(long, conflicts_with = "name")]
        uuid: Option<String>,
        /// Also plain-text mentions of the page.
        #[arg(long)]
        unlinked: bool,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// List tasks by status, tag, page, priority and dates.
    Tasks(TasksArgs),
    /// Run a Logseq query (simple DSL or advanced query).
    Query {
        /// The query, e.g. `(and (task TODO) [[project]])`.
        dsl: String,
        /// Page that `<% current page %>` refers to.
        #[arg(long)]
        current_page: Option<String>,
        /// Page size.
        #[arg(long)]
        limit: Option<u32>,
        /// `next_cursor` of the previous result.
        #[arg(long)]
        cursor: Option<String>,
        #[command(flatten)]
        opts: QueryOpts,
    },
    /// List every MCP tool with its access (read/write/delete) and argument schema.
    Tools {
        /// Print the full catalog as JSON (names, descriptions, input schemas).
        #[arg(long)]
        json: bool,
    },
    /// Call any MCP tool by name with JSON arguments (`-` reads them from stdin).
    Call {
        /// Tool name (see `tools`).
        tool: String,
        /// JSON object with the arguments (default `{}`; `-` = stdin).
        args: Option<String>,
        #[command(flatten)]
        opts: QueryOpts,
    },
}

/// Options of `tasks`.
#[derive(Debug, Args)]
pub struct TasksArgs {
    /// Markers to keep (repeatable or comma-separated): TODO, DOING, NOW, LATER, WAITING, DONE,
    /// CANCELED.
    #[arg(long, value_delimiter = ',')]
    pub status: Vec<String>,
    /// Open tasks only (TODO, DOING, NOW, LATER, WAITING).
    #[arg(long, conflicts_with_all = ["done", "status"])]
    pub open: bool,
    /// Finished tasks only (DONE).
    #[arg(long, conflicts_with = "status")]
    pub done: bool,
    /// Tasks tagged with or linking this page (`#tag`, `[[tag]]`, inherited from parents).
    #[arg(long)]
    pub tag: Option<String>,
    /// Tasks on this page.
    #[arg(long)]
    pub page: Option<String>,
    /// Priority A, B or C.
    #[arg(long)]
    pub priority: Option<String>,
    /// Scheduled on or after this day (`yyyy-mm-dd`, `today`, `tomorrow`, `+3d`, `-1w`).
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub scheduled_from: Option<String>,
    /// Scheduled on or before this day.
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub scheduled_to: Option<String>,
    /// Deadline on or after this day.
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub deadline_from: Option<String>,
    /// Deadline on or before this day.
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub deadline_to: Option<String>,
    /// Earliest of scheduled/deadline on or after this day.
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub due_from: Option<String>,
    /// Earliest of scheduled/deadline on or before this day.
    #[arg(long, value_name = "DAY", allow_hyphen_values = true)]
    pub due_to: Option<String>,
    /// Open tasks whose scheduled/deadline date is already past.
    #[arg(long, conflicts_with_all = ["done", "due_from", "due_to", "upcoming"])]
    pub overdue: bool,
    /// Open tasks due from today to N days ahead.
    #[arg(long, value_name = "DAYS", conflicts_with_all = ["done", "due_from", "due_to"])]
    pub upcoming: Option<u32>,
    /// Page size (max 500).
    #[arg(long)]
    pub limit: Option<u32>,
    /// `next_cursor` of the previous result.
    #[arg(long)]
    pub cursor: Option<String>,
    #[command(flatten)]
    pub opts: QueryOpts,
}

impl QueryCommand {
    /// Subcommand name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Info { .. } => "info",
            Self::Search { .. } => "search",
            Self::Page { .. } => "page",
            Self::Block { .. } => "block",
            Self::Pages { .. } => "pages",
            Self::Journals { .. } => "journals",
            Self::Today { .. } => "today",
            Self::Backlinks { .. } => "backlinks",
            Self::Tasks(_) => "tasks",
            Self::Query { .. } => "query",
            Self::Tools { .. } => "tools",
            Self::Call { .. } => "call",
        }
    }
}

/// A day argument: `yyyy-mm-dd`, `today`, `tomorrow`, `yesterday` or an offset from today
/// (`+3d`, `-2w`, `7d`), relative to `today`.
pub fn parse_day(v: &str, today: jiff::civil::Date) -> anyhow::Result<String> {
    let s = v.trim().to_ascii_lowercase();
    let offset = |days: i64| -> anyhow::Result<String> {
        let d = today
            .checked_add(jiff::Span::new().days(days))
            .with_context(|| format!("day out of range: {v}"))?;
        Ok(d.to_string())
    };
    match s.as_str() {
        "today" => return offset(0),
        "tomorrow" => return offset(1),
        "yesterday" => return offset(-1),
        _ => {}
    }
    if let Ok(d) = s.parse::<jiff::civil::Date>() {
        return Ok(d.to_string());
    }
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(&s)),
    };
    let (num, unit) = rest.split_at(rest.len().saturating_sub(1));
    let n: i64 = num
        .parse()
        .with_context(|| format!("`{v}`: expected yyyy-mm-dd, today, tomorrow or +Nd/-Nw"))?;
    match unit {
        "d" => offset(sign * n),
        "w" => offset(sign * n * 7),
        _ => bail!("`{v}`: expected yyyy-mm-dd, today, tomorrow or +Nd/-Nw"),
    }
}

fn today() -> jiff::civil::Date {
    jiff::Zoned::now().date()
}

/// Builds the JSON arguments of `tasks` (`today` anchors relative days).
pub fn tasks_args(a: &TasksArgs, today: jiff::civil::Date) -> anyhow::Result<Value> {
    let mut m = Map::new();
    let status: Vec<String> = if a.open || a.overdue || a.upcoming.is_some() {
        OPEN.iter().map(|s| (*s).to_owned()).collect()
    } else if a.done {
        vec!["DONE".to_owned()]
    } else {
        a.status
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    };
    if !status.is_empty() {
        m.insert("status".into(), json!(status));
    }
    put(&mut m, "tag", a.tag.clone());
    put(&mut m, "page", a.page.clone());
    put(&mut m, "priority", a.priority.clone());
    let days = [
        ("scheduled_after", &a.scheduled_from),
        ("scheduled_before", &a.scheduled_to),
        ("deadline_after", &a.deadline_from),
        ("deadline_before", &a.deadline_to),
        ("due_after", &a.due_from),
        ("due_before", &a.due_to),
    ];
    for (key, v) in days {
        if let Some(v) = v {
            m.insert(key.into(), json!(parse_day(v, today)?));
        }
    }
    if a.overdue {
        m.insert("due_before".into(), json!(parse_day("yesterday", today)?));
    }
    if let Some(n) = a.upcoming {
        m.insert("due_after".into(), json!(parse_day("today", today)?));
        m.insert(
            "due_before".into(),
            json!(parse_day(&format!("+{n}d"), today)?),
        );
    }
    if let Some(n) = a.limit {
        m.insert("limit".into(), json!(n));
    }
    put(&mut m, "cursor", a.cursor.clone());
    Ok(Value::Object(m))
}

fn put(m: &mut Map<String, Value>, key: &str, v: Option<String>) {
    if let Some(v) = v {
        m.insert(key.to_owned(), Value::String(v));
    }
}

/// Tool name and arguments of a command (`None` for `tools`).
pub fn plan(cmd: &QueryCommand) -> anyhow::Result<Option<(&QueryOpts, String, Value)>> {
    let mut m = Map::new();
    let (opts, tool) = match cmd {
        QueryCommand::Tools { .. } => return Ok(None),
        QueryCommand::Info { opts } => (opts, "get_graph_info"),
        QueryCommand::Search {
            query,
            limit,
            kind,
            page,
            opts,
        } => {
            m.insert("query".into(), json!(query));
            if let Some(n) = limit {
                m.insert("limit".into(), json!(n));
            }
            put(&mut m, "kind", kind.clone());
            put(&mut m, "page", page.clone());
            (opts, "search")
        }
        QueryCommand::Page {
            name,
            tree,
            depth,
            opts,
        } => {
            m.insert("name".into(), json!(name));
            if *tree {
                if let Some(d) = depth {
                    m.insert("max_depth".into(), json!(d));
                }
                (opts, "get_page_blocks_tree")
            } else {
                (opts, "get_page")
            }
        }
        QueryCommand::Block {
            uuid,
            tree,
            parents,
            opts,
        } => {
            m.insert("uuid".into(), json!(uuid));
            if *tree {
                (opts, "get_block_tree")
            } else {
                m.insert("include_children".into(), json!(true));
                if *parents {
                    m.insert("include_parents".into(), json!(true));
                }
                (opts, "get_block")
            }
        }
        QueryCommand::Pages {
            namespace,
            tag,
            modified_since,
            journals,
            limit,
            cursor,
            opts,
        } => {
            put(&mut m, "namespace", namespace.clone());
            put(&mut m, "tag", tag.clone());
            if let Some(v) = modified_since {
                m.insert("modified_since".into(), json!(parse_day(v, today())?));
            }
            if *journals {
                m.insert("include_journals".into(), json!(true));
            }
            if let Some(n) = limit {
                m.insert("limit".into(), json!(n));
            }
            put(&mut m, "cursor", cursor.clone());
            (opts, "list_pages")
        }
        QueryCommand::Journals {
            from,
            to,
            limit,
            cursor,
            opts,
        } => {
            for (k, v) in [("from", from), ("to", to)] {
                if let Some(v) = v {
                    m.insert(k.into(), json!(parse_day(v, today())?));
                }
            }
            if let Some(n) = limit {
                m.insert("limit".into(), json!(n));
            }
            put(&mut m, "cursor", cursor.clone());
            (opts, "list_journals")
        }
        QueryCommand::Today { opts } => (opts, "get_today_journal"),
        QueryCommand::Backlinks {
            name,
            uuid,
            unlinked,
            opts,
        } => {
            if name.is_none() && uuid.is_none() {
                bail!("give a page name or --uuid");
            }
            put(&mut m, "name", name.clone());
            put(&mut m, "uuid", uuid.clone());
            if *unlinked {
                m.insert("include_unlinked".into(), json!(true));
            }
            (opts, "backlinks")
        }
        QueryCommand::Tasks(a) => {
            return Ok(Some((&a.opts, "tasks".into(), tasks_args(a, today())?)));
        }
        QueryCommand::Query {
            dsl,
            current_page,
            limit,
            cursor,
            opts,
        } => {
            m.insert("dsl".into(), json!(dsl));
            put(&mut m, "current_page", current_page.clone());
            if let Some(n) = limit {
                m.insert("limit".into(), json!(n));
            }
            put(&mut m, "cursor", cursor.clone());
            (opts, "query")
        }
        QueryCommand::Call { tool, args, opts } => {
            let text = match args.as_deref() {
                None => "{}".to_owned(),
                Some("-") => {
                    let mut s = String::new();
                    std::io::stdin()
                        .read_to_string(&mut s)
                        .context("reading arguments from stdin")?;
                    s
                }
                Some(s) => s.to_owned(),
            };
            let v: Value = serde_json::from_str(if text.trim().is_empty() { "{}" } else { &text })
                .context("arguments must be a JSON object")?;
            if !v.is_object() {
                bail!("arguments must be a JSON object");
            }
            if !catalog().iter().any(|t| &t.name == tool) {
                bail!("unknown tool `{tool}` (see `tools`)");
            }
            return Ok(Some((opts, tool.clone(), v)));
        }
    };
    Ok(Some((opts, tool.to_owned(), Value::Object(m))))
}

/// Writes `text` and a newline to stdout; a closed pipe (`| head`) is not an error.
fn emit(text: &str) -> anyhow::Result<()> {
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

fn print_catalog(json_out: bool) -> anyhow::Result<()> {
    let tools = catalog();
    if json_out {
        let v: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "access": t.access.as_str(),
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect();
        return emit(&serde_json::to_string_pretty(&v)?);
    }
    let mut text = String::new();
    for t in &tools {
        let args: Vec<&str> = t.input_schema["properties"]
            .as_object()
            .map(|p| p.keys().map(String::as_str).collect())
            .unwrap_or_default();
        text.push_str(&format!(
            "{:<22} {:<6} {}\n",
            t.name,
            t.access.as_str(),
            t.description
        ));
        if !args.is_empty() {
            text.push_str(&format!("{:<29} args: {}\n", "", args.join(", ")));
        }
    }
    emit(text.trim_end())
}

/// Prints a tool outcome and returns the exit code.
pub fn print_outcome(
    out: Result<LocalOutput, LocalError>,
    json_out: bool,
) -> anyhow::Result<ExitCode> {
    match out {
        Ok(o) if json_out => {
            emit(&serde_json::to_string_pretty(&o.value)?)?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(o) => {
            emit(o.markdown.trim_end())?;
            Ok(ExitCode::SUCCESS)
        }
        Err(e) => {
            if json_out {
                emit(&serde_json::to_string_pretty(&e.to_value())?)?;
            }
            eprintln!("{e}");
            Ok(ExitCode::from(EXIT_TOOL_ERROR))
        }
    }
}

/// Runs a query command.
pub fn run(cmd: QueryCommand) -> anyhow::Result<ExitCode> {
    if let QueryCommand::Tools { json } = &cmd {
        print_catalog(*json)?;
        return Ok(ExitCode::SUCCESS);
    }
    let Some((opts, tool, args)) = plan(&cmd)? else {
        return Ok(ExitCode::SUCCESS);
    };
    let out = target::call(opts, &tool, args)?;
    print_outcome(out, opts.json)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
