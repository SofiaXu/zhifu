//! Three-way reconciliation uses the last acknowledged server revision as
//! ancestor. Clock skew and the order of concurrent devices do not win edits.
use anyhow::Result;
use uuid::Uuid;
use zhifu_core::{Link, Note, now};

fn field<T: Clone + PartialEq>(base: &T, local: &T, remote: &T) -> Option<T> {
    if local == base {
        Some(remote.clone())
    } else if remote == base || local == remote {
        Some(local.clone())
    } else {
        None
    }
}

fn merge(base: &Note, local: &Note, remote: &Note) -> Option<Note> {
    if local.deleted != remote.deleted
        || local.kind != base.kind
        || remote.kind != base.kind
        || base.kind == "source"
    {
        return None;
    }
    let mut next = remote.clone();
    next.title = field(&base.title, &local.title, &remote.title)?;
    next.status = field(&base.status, &local.status, &remote.status)?;
    next.project = field(&base.project, &local.project, &remote.project)?;
    next.tags = field(&base.tags, &local.tags, &remote.tags)?;
    next.aliases = field(&base.aliases, &local.aliases, &remote.aliases)?;
    next.links = field(&base.links, &local.links, &remote.links)?;
    next.attachments = field(&base.attachments, &local.attachments, &remote.attachments)?;
    next.body = match field(&base.body, &local.body, &remote.body) {
        Some(body) => body,
        None => {
            // A very large adversarial diff can consume excessive CPU. Preserve
            // both full records instead of trying an unbounded automatic merge.
            if base.body.len() + local.body.len() + remote.body.len() > 3 * 1024 * 1024 {
                return None;
            }
            diffy::merge(&base.body, &local.body, &remote.body).ok()?
        }
    };
    if &next != remote {
        next.updated = now();
    }
    next.validate().ok()?;
    Some(next)
}

pub(super) fn fork(note: &Note, rel: &str) -> Note {
    let mut copy = note.clone();
    copy.id = Uuid::new_v4().to_string();
    copy.links.push(Link {
        target: note.id.clone(),
        rel: rel.into(),
    });
    copy.updated = now();
    copy
}

#[derive(Default)]
pub(super) struct Resolution {
    pub writes: Vec<Note>,
    pub conflict: Vec<String>,
    pub merged: bool,
    pub immutable_collision: bool,
}

pub(super) fn resolve(
    local: Option<&Note>,
    remote: &Note,
    changed: bool,
    ancestor: impl FnOnce() -> Result<Option<Note>>,
) -> Result<Resolution> {
    let mut result = Resolution::default();
    match local {
        Some(local) if super::digest(local)? == super::digest(remote)? => {}
        Some(local) if local.kind == "source" || local.kind != remote.kind => {
            // Neither a source nor an existing UUID's kind can be overwritten.
            // Keep both original identities untouched, append the two alternatives
            // under fresh IDs so both machines receive all of the evidence.
            result.immutable_collision = true;
            for note in [local, remote] {
                let fork = fork(note, "conflicts_with");
                result.conflict.push(fork.id.clone());
                result.writes.push(fork);
            }
        }
        Some(local) if changed => {
            if let Some(next) = ancestor()?.as_ref().and_then(|b| merge(b, local, remote)) {
                result.merged = true;
                if next != *local {
                    result.writes.push(next);
                }
            } else {
                let copy = fork(local, "conflicts_with");
                result.conflict.push(copy.id.clone());
                result.writes.extend([remote.clone(), copy]);
            }
        }
        _ => result.writes.push(remote.clone()),
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_edits_and_metadata_merge() {
        let base = Note::new("knowledge", "优化", "a\nb\nc\nd\ne\n");
        let mut local = base.clone();
        local.body = "x\nb\nc\nd\ne\n".into();
        local.status = "已证明".into();
        let mut remote = base.clone();
        remote.body = "a\nb\nc\nd\ny\n".into();
        remote.tags.push("复现".into());
        let merged = merge(&base, &local, &remote).unwrap();
        assert_eq!(merged.body, "x\nb\nc\nd\ny\n");
        assert_eq!(merged.status, local.status);
        assert_eq!(merged.tags, remote.tags);
    }

    #[test]
    fn retain_conflicting_edits_and_deletions() -> Result<()> {
        let base = Note::new("knowledge", "优化", "a\n");
        for (ld, rd) in [(false, false), (true, false), (false, true)] {
            let mut local = base.clone();
            local.body = "失败\n".into();
            local.deleted = ld;
            let mut remote = base.clone();
            remote.body = "成功\n".into();
            remote.deleted = rd;
            let result = resolve(Some(&local), &remote, true, || Ok(Some(base.clone())))?;
            assert_eq!(result.writes[0], remote);
            let copy = &result.writes[1];
            assert_ne!(copy.id, local.id);
            assert_eq!(copy.body, local.body);
            assert_eq!(copy.deleted, ld);
            assert_eq!(copy.links[0].target, local.id);
        }
        Ok(())
    }

    #[test]
    fn source_collision_never_mutates_the_original() -> Result<()> {
        let local = Note::new("source", "论文", "摘要 A");
        let mut remote = local.clone();
        remote.body = "摘要 B".into();
        let r = resolve(Some(&local), &remote, true, || panic!())?;
        assert!(r.immutable_collision && r.writes.len() == 2);
        assert!(r.writes.iter().all(|n| n.id != local.id));
        Ok(())
    }
}
