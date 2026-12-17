//! All commands emit JSON, except the protocol-specific stdout of hooks.
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{io::Read, path::PathBuf};
use zhifu_core::{Note, Vault, now};
mod checkpoint;
mod exchange;
mod imports;
mod local;
mod mcp;
mod project;
mod recall;
mod remote;
mod reproduce;
mod research;
mod schedule;
mod semantic;
mod serve;
mod sync;

#[derive(Parser)]
#[command(version, about = "知府 · 个人与团队研究知识库")]
struct Cli {
    #[arg(long, env = "ZHIFU_HOME", global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Initialize the local data repository
    Init,
    #[command(subcommand)]
    Imports(imports::ImportCmd),
    /// Research timeline, evidence graph, corrections and handoff
    #[command(subcommand)]
    Research(research::ResearchCmd),
    /// Approve fixed local experiments and verify outputs in an isolated container
    #[command(subcommand)]
    Reproduce(reproduce::ReproduceCmd),
    #[command(subcommand)]
    Exchange(exchange::ExchangeCmd),
    #[command(subcommand)]
    Semantic(semantic::SemanticCmd),
    /// Start the local, short-lived web workspace
    Serve(serve::ServeArgs),
    /// Read-only stdio MCP endpoint, scoped to an explicit project
    Mcp {
        #[arg(long)]
        project: String,
    },
    /// Fuse notes, research records and authorized team results on this device
    Recall(recall::Recall),
    /// Save evidence and create a pending inbox record
    Capture(local::Capture),
    /// Search all projects. Empty query lists by date
    Search {
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Show {
        id: String,
        #[arg(long)]
        rev: Option<String>,
    },
    Related {
        id: String,
    },
    /// Apply a JSON knowledge proposal from stdin
    Organize {
        #[arg(long)]
        dry_run: bool,
    },
    /// Diagnose links, evidence, stale claims and attachments
    Maintain {
        #[arg(long)]
        topics: bool,
    },
    Doctor,
    /// Verified offline copy for local upgrade or recovery in a new directory
    Checkpoint {
        #[arg(long)]
        to: PathBuf,
    },
    Reindex,
    History {
        id: String,
    },
    /// Archive a mutable note without destroying its history
    Delete {
        id: String,
    },
    Restore {
        id: String,
        rev: String,
    },
    /// Resolve and verify an attachment
    Object {
        sha256: String,
    },
    #[command(subcommand)]
    Project(project::ProjectCmd),
    /// Scan authorized project files for changes
    Scan {
        #[arg(long)]
        project: Option<String>,
    },
    /// Read Codex SessionStart / Stop JSON from stdin
    Hook,
    /// Print opt-in hooks without modifying the harness
    HooksConfig {
        /// Also enable on-device matching before the task starts
        #[arg(long)]
        recall: bool,
    },
    #[command(subcommand)]
    Schedule(schedule::ScheduleCmd),
    Sync(sync::SyncArgs),
    #[command(subcommand)]
    Team(remote::Team),
    #[command(subcommand)]
    Admin(remote::Admin),
}
fn input() -> Result<String> {
    let mut s = String::new();
    std::io::stdin()
        .take(9 * 1024 * 1024 + 1)
        .read_to_string(&mut s)?;
    ensure!(s.len() <= 9 * 1024 * 1024, "input too large");
    Ok(s.trim_start_matches('\u{feff}').to_owned())
}
fn run(cli: Cli) -> Result<Value> {
    let root = match cli.home {
        Some(p) => std::path::absolute(p)?,
        None => dirs::home_dir().context("home not found")?.join(".zhifu"),
    };
    if matches!(cli.command, Cmd::Init) {
        let v = Vault::init(root)?;
        return Ok(json!({"home":v.root,"schema":1,"head":v.head()?}));
    }
    if let Cmd::Serve(args) = cli.command {
        return serve::run(root, args);
    }
    if let Cmd::Mcp { project } = cli.command {
        return mcp::run(root, project);
    }
    let v = Vault::open(root)?;
    if matches!(
        &cli.command,
        Cmd::Organize { .. }
            | Cmd::Sync(_)
            | Cmd::Team(remote::Team::Publish { .. } | remote::Team::Share { .. })
            | Cmd::Doctor
            | Cmd::Maintain { .. }
    ) {
        v.verify_sources()?;
    }
    match cli.command {
        Cmd::Init | Cmd::Serve(_) | Cmd::Mcp { .. } => unreachable!(),
        Cmd::Research(c) => research::run(&v, c),
        Cmd::Reproduce(c) => reproduce::run(v, c),
        Cmd::Imports(c) => imports::run(&v, c),
        Cmd::Exchange(c) => exchange::run(&v, c),
        Cmd::Semantic(c) => semantic::run(&v, c),
        Cmd::Recall(c) => recall::run(&v, c),
        Cmd::Capture(a) => local::capture(&v, a),
        Cmd::Search {
            query,
            project,
            kind,
            limit,
        } => Ok(json!(v.search(
            query.trim(),
            project.as_deref(),
            kind.as_deref(),
            limit
        )?)),
        Cmd::Show { id, rev } => Ok(json!(match rev {
            Some(r) => v.at(&id, &r)?,
            None => v.get(&id)?,
        })),
        Cmd::Related { id } => Ok(json!(v.related(&id)?)),
        Cmd::Organize { dry_run } => local::organize(&v, &input()?, dry_run),
        Cmd::Maintain { topics } => local::maintain(&v, topics),
        Cmd::Reindex => Ok(json!({"indexed":v.reindex()?})),
        Cmd::Checkpoint { to } => checkpoint::run(&v, to),
        Cmd::Doctor => Ok(
            json!({"home":v.root,"head":v.head()?,"schema":1,"version":env!("CARGO_PKG_VERSION"),"build":"research-02","notes":v.all()?.len(),"research_records":v.records()?.len(),"index_ok":v.search("",None,None,1).is_ok(),"projects":project::config(&v)?.projects.len(),"issues":local::maintain(&v,false)?}),
        ),
        Cmd::Delete { id } => {
            let mut n = v.get(&id)?;
            n.deleted = true;
            n.updated = now();
            v.apply(vec![n], "Archive note")?;
            Ok(json!({"deleted":id}))
        }
        Cmd::Restore { id, rev } => {
            let mut n = v.at(&id, &rev)?;
            n.updated = now();
            v.apply(vec![n.clone()], "Restore previous revision")?;
            Ok(json!(n))
        }
        Cmd::History { id } => Ok(json!({"history":v.history(&id)?.lines().collect::<Vec<_>>()})),
        Cmd::Object { sha256 } => {
            let p = v.object(&sha256)?;
            ensure!(
                zhifu_core::hash_reader(std::fs::File::open(&p)?)? == sha256,
                "checksum mismatch"
            );
            Ok(json!({"path":p}))
        }
        Cmd::Project(c) => project::run(&v, c),
        Cmd::Scan { project } => project::scan(&v, project.as_deref()),
        Cmd::Hook => project::hook(&v, &input()?),
        Cmd::HooksConfig { recall } => {
            let hook = json!([{"hooks":[{"type":"command","command":"zhifu hook","timeout":15}]}]);
            let mut hooks = json!({"SessionStart":hook,"Stop":hook});
            if recall {
                hooks["UserPromptSubmit"] = hook;
            }
            Ok(json!({"hooks":hooks}))
        }
        Cmd::Schedule(c) => schedule::run(&v, c),
        Cmd::Sync(c) => sync::run(&v, c),
        Cmd::Team(c) => remote::team(&v, c),
        Cmd::Admin(c) => remote::admin(&v, c),
    }
}
fn main() {
    let cli = Cli::parse();
    let hook = matches!(cli.command, Cmd::Hook);
    match run(cli) {
        Ok(Value::Null) => (),
        Ok(value) => println!("{value}"),
        Err(e) => {
            eprintln!("{}", json!({"error":format!("{e:#}")}));
            if hook {
                println!("{{}}")
            } else {
                std::process::exit(1)
            }
        }
    }
}
