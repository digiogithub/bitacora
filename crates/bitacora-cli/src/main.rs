//! `bitacora-cli`: headless binary. Its commands live in the `bitacora_cli` library, shared
//! with the desktop binary (`bitacora <command>`, ADR-037); `self-update` is only here.

use std::process::ExitCode;

use bitacora_cli::cmd;
use bitacora_core as _;
use clap::{Parser, Subcommand};

/// Headless Bitacora commands.
#[derive(Debug, Parser)]
#[command(name = "bitacora-cli", version, about)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    #[command(flatten)]
    Shared(bitacora_cli::Command),
    /// Replace this binary with the newest GitHub release (checksum-verified).
    SelfUpdate(cmd::self_update::SelfUpdateArgs),
}

impl CliCommand {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        match self {
            CliCommand::Shared(c) => c.name(),
            CliCommand::SelfUpdate(_) => "self-update",
        }
    }
}

fn main() -> ExitCode {
    bitacora_cli::install_crash_hook("bitacora-cli");
    match Cli::parse().command {
        CliCommand::Shared(c) => bitacora_cli::run("bitacora-cli", c),
        CliCommand::SelfUpdate(args) => match cmd::self_update::run(&args) {
            Ok(o) => {
                cmd::self_update::print(&o);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("bitacora-cli self-update: {e:#}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subcommands() {
        let cli =
            Cli::try_parse_from(["bitacora-cli", "sync", "--graph", "/tmp/g"]).expect("parse");
        assert_eq!(cli.command.name(), "sync");
        assert!(Cli::try_parse_from(["bitacora-cli", "sync"]).is_err());
        for name in ["reindex", "doctor"] {
            let cli = Cli::try_parse_from(["bitacora-cli", name, "--graph", "/tmp/g", "--json"])
                .expect("parse");
            assert_eq!(cli.command.name(), name);
            assert!(Cli::try_parse_from(["bitacora-cli", name]).is_err());
        }
        let cli =
            Cli::try_parse_from(["bitacora-cli", "serve", "--graph", "/tmp/g", "--port", "0"])
                .expect("parse serve");
        assert_eq!(cli.command.name(), "serve");
        assert!(Cli::try_parse_from(["bitacora-cli", "serve"]).is_err());
    }

    #[test]
    fn parses_semantic_subcommands() {
        for action in ["status", "resync", "purge"] {
            let cli = Cli::try_parse_from(["bitacora-cli", "semantic", action, "--graph", "/g"])
                .expect("parse");
            assert_eq!(cli.command.name(), "semantic");
        }
        let cli = Cli::try_parse_from([
            "bitacora-cli",
            "semantic",
            "search",
            "--graph",
            "/g",
            "--limit",
            "5",
            "what did I decide",
        ])
        .expect("parse search");
        assert_eq!(cli.command.name(), "semantic");
        assert!(Cli::try_parse_from(["bitacora-cli", "semantic", "status"]).is_err());
    }

    #[test]
    fn serve_permission_flags_default_off() {
        let parse = |extra: &[&str]| {
            let mut a = vec!["bitacora-cli", "serve", "--graph", "/tmp/g"];
            a.extend_from_slice(extra);
            match Cli::try_parse_from(a).expect("parse serve").command {
                CliCommand::Shared(bitacora_cli::Command::Serve(s)) => s,
                other => panic!("not serve: {}", other.name()),
            }
        };
        let off = parse(&[]);
        assert!(!off.allow_writes && !off.allow_deletes && !off.api);
        let on = parse(&["--allow-writes", "--allow-deletes", "--api"]);
        assert!(on.allow_writes && on.allow_deletes && on.api);
    }

    #[test]
    fn serve_help_documents_permission_flags() {
        use clap::CommandFactory as _;
        let mut cmd = Cli::command();
        let serve = cmd.find_subcommand_mut("serve").expect("serve");
        let help = serve.render_long_help().to_string();
        for flag in ["--allow-writes", "--allow-deletes", "--api"] {
            assert!(help.contains(flag), "{help}");
        }
    }
}
