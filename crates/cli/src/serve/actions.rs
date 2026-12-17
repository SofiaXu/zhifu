use super::*;
use serde::Deserialize;
use std::{
    io::Seek,
    process::{Command, Stdio},
};
use zhifu_core::{hash_reader, valid_hash, valid_id};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Include,
    Exclude,
    Only,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Pause,
    Resume,
    Retry,
    Revoke,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Recall {
        query: String,
        project: Option<String>,
        tag: Option<String>,
        local_only: bool,
    },
    Note {
        id: String,
        revision: Option<String>,
    },
    Attachment {
        id: String,
        hash: String,
        revision: Option<String>,
    },
    Research {
        project: Option<String>,
    },
    Record {
        id: String,
    },
    Imports {},
    Preview {
        project: String,
        offset: u32,
    },
    Discover {
        project: String,
    },
    Select {
        project: String,
        ids: Vec<String>,
        mode: Selection,
    },
    Control {
        project: String,
        state: Control,
    },
    Budget {
        project: String,
        items: u32,
        seconds: u32,
        bytes: u32,
        tokens: u32,
    },
    Host {
        project: String,
        host: Option<String>,
        remote: bool,
    },
    Recipes {},
    Reproduce {
        name: String,
    },
    Exchange {},
    Grant {
        project: String,
        allow: bool,
    },
    Cache {
        hours: u8,
    },
    Stop {},
}

fn label(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 180
        && !s.starts_with('-')
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}

fn project_arg(project: &str) -> Result<String> {
    ensure!(label(project), "invalid project");
    Ok(format!("--project={project}"))
}

// Positional values are separated by --, options use --name=value. No shell,
// arbitrary subcommands, paths, recipe definitions or input scripts are accepted.
impl Action {
    pub fn failure(&self) -> &'static str {
        match self {
            Self::Note { .. } | Self::Record { .. } => "资料或版本不可用，请刷新索引。",
            Self::Attachment { .. } => "附件缺失或校验失败，请在本机核查。",
            Self::Reproduce { .. } => "未执行配方，请检查授权、镜像、输入摘要和本机 Docker。",
            Self::Grant { .. } | Self::Cache { .. } | Self::Exchange {} => {
                "无法更新或读取权限，请检查登录状态、项目授权和服务器策略。"
            }
            Self::Recall { .. } | Self::Research { .. } | Self::Recipes {} => {
                "无法读取本机内容，请检查资料库和命令版本。"
            }
            _ => "历史资料操作未完成，请检查项目授权、预算和任务状态。",
        }
    }

    fn args(&self) -> Result<Vec<String>> {
        let args = match self {
            Self::Recall {
                query,
                project,
                tag,
                local_only,
            } => {
                ensure!(
                    query.len() <= 4096 && !query.contains('\0'),
                    "invalid query"
                );
                let mut a = vec!["recall".into(), "--limit=120".into()];
                if *local_only {
                    a.push("--local-only".into());
                }
                if let Some(p) = project {
                    a.push(project_arg(p)?);
                }
                if let Some(tag) = tag {
                    ensure!(tag.len() <= 256 && !tag.contains('\0'), "invalid tag");
                    a.push(format!("--tag={tag}"));
                }
                a.extend(["--".into(), query.clone()]);
                a
            }
            Self::Research { project } => {
                let mut a = vec!["research".into(), "overview".into()];
                if let Some(p) = project {
                    a.push(project_arg(p)?);
                }
                a
            }
            Self::Record { id } => {
                ensure!(valid_hash(id), "invalid record");
                vec!["research".into(), "show".into(), id.clone()]
            }
            Self::Recipes {} => vec!["reproduce".into(), "list".into()],
            Self::Reproduce { name } => {
                ensure!(
                    (1..=64).contains(&name.len())
                        && name.as_bytes()[0].is_ascii_alphanumeric()
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
                    "invalid recipe name"
                );
                vec!["reproduce".into(), "run".into(), "--".into(), name.clone()]
            }
            Self::Imports {} => vec!["imports".into(), "progress".into()],
            Self::Preview { project, offset } => vec![
                "imports".into(),
                "preview".into(),
                project_arg(project)?,
                "--limit=20".into(),
                format!("--offset={offset}"),
            ],
            Self::Discover { project } => {
                vec!["imports".into(), "discover".into(), project_arg(project)?]
            }
            Self::Select { project, ids, mode } => {
                ensure!(
                    (1..=400).contains(&ids.len()) && ids.iter().all(|id| valid_hash(id)),
                    "invalid selection"
                );
                let mut a = vec!["imports".into(), "select".into(), project_arg(project)?];
                a.extend(ids.iter().map(|id| format!("--id={id}")));
                match mode {
                    Selection::Only => a.push("--only".into()),
                    Selection::Exclude => a.push("--exclude".into()),
                    Selection::Include => (),
                }
                a
            }
            Self::Budget {
                project,
                items,
                seconds,
                bytes,
                tokens,
            } => {
                ensure!(
                    (1..=1000).contains(items)
                        && (1..=86400).contains(seconds)
                        && (1..=268435456).contains(bytes)
                        && (1..=1000000).contains(tokens),
                    "invalid budget"
                );
                vec![
                    "imports".into(),
                    "budget".into(),
                    project_arg(project)?,
                    format!("--items={items}"),
                    format!("--seconds={seconds}"),
                    format!("--bytes={bytes}"),
                    format!("--tokens={tokens}"),
                ]
            }
            Self::Host {
                project,
                host,
                remote,
            } => {
                let mut a = vec!["imports".into(), "authorize".into(), project_arg(project)?];
                match host {
                    Some(host) => {
                        ensure!(
                            (1..=64).contains(&host.len())
                                && host
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
                            "invalid host"
                        );
                        a.push(format!("--host={host}"));
                        if *remote {
                            a.push("--remote".into());
                        }
                    }
                    None => {
                        ensure!(!remote, "invalid remote");
                        a.push("--off".into());
                    }
                }
                a
            }
            Self::Control { project, state } => {
                let verb = match state {
                    Control::Pause => "pause",
                    Control::Resume => "resume",
                    Control::Retry => "retry",
                    Control::Revoke => "revoke",
                };
                vec!["imports".into(), verb.into(), project_arg(project)?]
            }
            Self::Exchange {} => vec!["exchange".into(), "status".into()],
            Self::Grant { project, allow } => vec![
                "exchange".into(),
                if *allow { "allow" } else { "revoke" }.into(),
                project_arg(project)?,
            ],
            Self::Cache { hours } => {
                ensure!(*hours <= 168, "invalid cache lifetime");
                vec![
                    "exchange".into(),
                    "cache".into(),
                    format!("--hours={hours}"),
                ]
            }
            _ => anyhow::bail!("operation not available as a command"),
        };
        Ok(args)
    }

    pub fn execute(self, root: &Path, exe: &Path) -> Result<(ResponseBox, &'static str)> {
        let value = match self {
            Self::Attachment { id, hash, revision } => {
                let mut file = {
                    let v = Vault::open(root.to_owned())?;
                    let note = note(&v, &id, revision.as_deref())?;
                    ensure!(
                        note.attachments.iter().any(|a| a.sha256 == hash),
                        "not an attachment"
                    );
                    let path = v.object(&hash)?.canonicalize()?;
                    ensure!(
                        path == v
                            .root
                            .canonicalize()?
                            .join("objects")
                            .join(&hash[..2])
                            .join(&hash),
                        "invalid location"
                    );
                    fs::File::open(path)?
                };
                ensure!(hash_reader(&mut file)? == hash, "checksum mismatch");
                file.rewind()?;
                return Ok((
                    Response::from_file(file).boxed(),
                    "application/octet-stream",
                ));
            }
            Self::Note { id, revision } => {
                let v = Vault::open(root.to_owned())?;
                let item = note(&v, &id, revision.as_deref())?;
                json!({"note":item,"history":v.history(&id)?.lines().collect::<Vec<_>>()})
            }
            _ => {
                let out = Command::new(exe)
                    .arg("--home")
                    .arg(root)
                    .args(self.args()?)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()?;
                ensure!(out.status.success(), "action failed");
                serde_json::from_slice::<Value>(&out.stdout)?
            }
        };
        Ok((
            Response::from_data(serde_json::to_vec(&value)?).boxed(),
            JSON,
        ))
    }
}

fn note(v: &Vault, id: &str, revision: Option<&str>) -> Result<zhifu_core::Note> {
    ensure!(valid_id(id), "invalid id");
    match revision {
        Some(hash) => v.at(id, hash),
        None => v.get(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_allowlist_is_not_a_command_line() {
        for bad in [
            json!({"op":"run","command":"anything"}),
            json!({"op":"discover","project":"P","path":"."}),
            json!({"op":"grant","project":"--help","allow":true}),
            json!({"op":"budget","project":"P","items":0,"bytes":1,"tokens":1,"seconds":1}),
            json!({"op":"reproduce","name":"../arbitrary"}),
            json!({"op":"reproduce","name":"--help"}),
            json!({"op":"reproduce","name":"foo;bar"}),
            json!({"op":"cache","hours":169}),
            json!({"op":"select","mode":"only","project":"P","ids":["file.txt"]}),
            json!({"op":"host","host":"invalid host","project":"P","remote":true}),
        ] {
            if let Ok(action) = serde_json::from_value::<Action>(bad) {
                assert!(action.args().is_err());
            }
        }
        let action: Action = serde_json::from_value(json!({
            "op":"recall","query":"--home","project":"P","tag":"--help","local_only":true
        }))
        .unwrap();
        assert_eq!(
            action.args().unwrap(),
            [
                "recall",
                "--limit=120",
                "--local-only",
                "--project=P",
                "--tag=--help",
                "--",
                "--home"
            ]
        );
    }
}
