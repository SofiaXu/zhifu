use super::*;
use reqwest::Method;
use zhifu_core::{sensitive, sha, valid_id};
#[derive(clap::Subcommand)]
pub enum Team {
    Search {
        query: String,
    },
    Ask {
        question: String,
    },
    Read {
        id: String,
    },
    Source {
        id: String,
    },
    Status,
    Share {
        id: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        corrects: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    Withdraw {
        id: String,
    },
    Rules,
    Rule {
        #[arg(long, conflicts_with = "tag", required_unless_present = "tag")]
        project: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        remove: bool,
    },
    Publish {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        project: Option<String>,
    },
}
#[derive(clap::Subcommand)]
pub enum Admin {
    Users,
    Stats,
    Audit,
    Jobs,
    Invite,
    Settings,
    /// Patch settings using a JSON object on stdin
    Configure,
    /// Patch user using a JSON object on stdin
    User {
        id: String,
    },
    Revoke {
        id: String,
    },
    Cancel {
        id: String,
    },
    Retry {
        id: String,
    },
    Withdraw {
        id: String,
    },
    Rollback {
        id: String,
        revision: u32,
    },
    Pause,
    Resume,
}
fn call(v: &Vault, m: Method, path: &str, data: Value) -> Result<Value> {
    let (c, base) = sync::client(v)?;
    let mutating = m != Method::GET;
    let mut req = c.request(m, format!("{base}/{path}"));
    if !data.is_null() {
        req = req.json(&data);
    }
    let res = req.send()?;
    let code = res.status();
    if matches!(code.as_u16(), 401 | 403) {
        sync::auth::clear_team(v, true)?;
        return Err(sync::auth::AccessDenied.into());
    }
    if mutating
        && code.is_success()
        && (path.ends_with("/withdraw")
            || path.ends_with("/rollback")
            || path.starts_with("admin/users/")
            || path == "admin/settings")
    {
        sync::auth::clear_team(v, false)?;
    }
    let value: Value = res.json()?;
    ensure!(code.is_success(), "{}: {}", code, value["error"]);
    Ok(value)
}
fn id(s: &str) -> Result<&str> {
    ensure!(valid_id(s), "invalid ID");
    Ok(s)
}
fn payload(n: &Note, source: &str, corrects: Option<&str>) -> Result<Value> {
    ensure!(
        n.kind == "knowledge" && !n.deleted,
        "only active knowledge can be shared"
    );
    ensure!(
        !source.trim().is_empty() && !sensitive(&format!("{}\n{}\n{source}", n.title, n.body)),
        "private path or credential, redact before sharing"
    );
    ensure!(
        !n.body.contains("file://")
            && !n.body.contains("zhifu://")
            && !n.body.contains("](../")
            && !n.body.contains("](./")
            && !n.links.iter().any(|l| n.body.contains(&l.target)),
        "remove local links"
    );
    if let Some(i) = corrects {
        id(i)?;
    }
    let body = format!("证据状态：{}\n\n{}", n.status, n.body);
    let key = sha(serde_json::to_vec(&(
        &n.id, &n.title, &body, source, corrects,
    ))?);
    Ok(json!({"title":n.title,"body":body,"client_id":key,"source":source,"corrects":corrects}))
}
pub fn team(v: &Vault, c: Team) -> Result<Value> {
    use Team::*;
    match c {
        Search { query } => {
            ensure!(!sensitive(&query), "sensitive query");
            let s: String = reqwest::Url::parse_with_params("https://localhost/", &[("q", query)])?
                .query()
                .unwrap()
                .into();
            call(v, Method::GET, &format!("team/entries?{s}"), Value::Null)
        }
        Ask { question } => {
            ensure!(!sensitive(&question), "sensitive question");
            call(v, Method::POST, "team/ask", json!({"question":question}))
        }
        Read { id: i } => call(
            v,
            Method::GET,
            &format!("team/entries/{}", id(&i)?),
            Value::Null,
        ),
        Source { id: i } => call(
            v,
            Method::GET,
            &format!("team/sources/{}", id(&i)?),
            Value::Null,
        ),
        Status => call(v, Method::GET, "team/submissions", Value::Null),
        Share {
            id: i,
            source,
            corrects,
            dry_run,
        } => {
            let data = payload(&v.get(&i)?, &source, corrects.as_deref())?;
            if dry_run {
                Ok(data)
            } else {
                call(v, Method::POST, "team/submissions", data)
            }
        }
        Withdraw { id: i } => call(
            v,
            Method::POST,
            &format!("team/submissions/{}/withdraw", id(&i)?),
            Value::Null,
        ),
        Rules => {
            let p = project::config(v)?;
            Ok(json!({"projects":p.share_projects,"tags":p.share_tags}))
        }
        Rule {
            project,
            tag,
            remove,
        } => {
            let mut c = project::config(v)?;
            let (set, value) = if let Some(p) = project {
                ensure!(
                    remove || c.projects.contains_key(&p),
                    "authorize project first"
                );
                (&mut c.share_projects, p)
            } else {
                (&mut c.share_tags, tag.context("missing tag")?)
            };
            ensure!(!value.trim().is_empty(), "empty rule");
            if remove {
                set.remove(&value);
            } else {
                set.insert(value);
            }
            project::save(v, &c)?;
            team(v, Rules)
        }
        Publish { dry_run, project } => {
            let c = project::config(v)?;
            let mut results = vec![];
            for n in v.all()? {
                if n.deleted
                    || n.kind != "knowledge"
                    || project.as_ref().is_some_and(|p| p != &n.project)
                {
                    continue;
                }
                if !c.share_projects.contains(&n.project)
                    && !n.tags.iter().any(|t| c.share_tags.contains(t))
                {
                    continue;
                }
                match payload(&n, "经授权的研究记录", None) {
                    Ok(data) => results.push(if dry_run {
                        data
                    } else {
                        call(v, Method::POST, "team/submissions", data)?
                    }),
                    Err(_) => results.push(json!({"blocked":n.id})),
                }
            }
            Ok(json!(results))
        }
    }
}
pub fn admin(v: &Vault, c: Admin) -> Result<Value> {
    use Admin::*;
    let (method, path, data) = match c {
        Users | Jobs | Audit | Stats | Settings => {
            let p = match c {
                Users => "users",
                Jobs => "jobs",
                Audit => "audit",
                Stats => "stats",
                _ => "settings",
            };
            (Method::GET, format!("admin/{p}"), Value::Null)
        }
        Invite => (Method::POST, "admin/invites".into(), Value::Null),
        Configure => (
            Method::PATCH,
            "admin/settings".into(),
            serde_json::from_str(&input()?)?,
        ),
        User { id: i } => (
            Method::PATCH,
            format!("admin/users/{}", id(&i)?),
            serde_json::from_str(&input()?)?,
        ),
        Revoke { id: i } => (
            Method::POST,
            format!("admin/users/{}/revoke", id(&i)?),
            Value::Null,
        ),
        Cancel { id: i } => (
            Method::POST,
            format!("admin/jobs/{}/cancel", id(&i)?),
            Value::Null,
        ),
        Retry { id: i } => (
            Method::POST,
            format!("admin/jobs/{}/retry", id(&i)?),
            Value::Null,
        ),
        Withdraw { id: i } => return team(v, Team::Withdraw { id: i }),
        Rollback { id: i, revision } => (
            Method::POST,
            format!("admin/entries/{}/rollback", id(&i)?),
            json!({"revision":revision}),
        ),
        Pause | Resume => (
            Method::PATCH,
            "admin/settings".into(),
            json!({"paused":matches!(c,Pause)}),
        ),
    };
    call(v, method, &path, data)
}
