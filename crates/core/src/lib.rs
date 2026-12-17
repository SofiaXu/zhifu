//! Portable v1 documents. Local files and the sync protocol use the same Note.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::LazyLock,
};
use uuid::Uuid;

mod index;
mod record;
mod vault;
pub use index::SemanticSearch;
pub use record::Record;
pub use vault::Vault;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub rel: String,
    pub target: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub schema: u32,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    pub project: String,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub links: Vec<Link>,
    pub attachments: Vec<Attachment>,
    pub updated: String,
    pub deleted: bool,
    #[serde(default)]
    pub body: String,
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
pub fn sha(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data.as_ref()))
}
pub fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn valid_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| id.to_string() == s)
}
pub fn hash_reader(mut f: impl Read) -> Result<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(hex::encode(h.finalize()))
}
pub fn atomic(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    let parent = path.parent().context("missing parent")?;
    fs::create_dir_all(parent)?;
    let mut t = tempfile::NamedTempFile::new_in(parent)?;
    t.write_all(data.as_ref())?;
    t.as_file().sync_all()?;
    t.persist(path)?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}
pub fn sensitive(text: &str) -> bool {
    static PAT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
 r"(?i)(-----BEGIN [A-Z ]*PRIVATE KEY|(?:^|[^a-z0-9])(?:sk-[a-z0-9_-]{10,}|gh[pousr]_[a-z0-9_]{12,}|github_pat_\w+|AKIA[A-Z0-9]{16}|Bearer\s+\S{8,}|eyJ[\w-]{10,}\.[\w-]+\.|(?:password|passwd|secret|access[_-]?token|api[_-]?key|token|密码|密钥)[\x22'\s]*[:=]\s*\S+)|://[^/\s:]+:[^/\s]+@|(?:^|[^a-z0-9])[a-z]:[\\/]|(?:/home|/Users|/root|/mnt/[a-z]|/private/var)/|\\\\[^\\\s]+\\|~/\.|[.]env\b)").unwrap()
    });
    PAT.is_match(text)
}
impl Note {
    pub fn new(kind: &str, title: &str, body: &str) -> Self {
        Self {
            schema: 1,
            id: Uuid::new_v4().to_string(),
            kind: kind.into(),
            title: title.into(),
            body: body.into(),
            status: "待验证".into(),
            project: String::new(),
            tags: vec![],
            aliases: vec![],
            links: vec![],
            attachments: vec![],
            updated: now(),
            deleted: false,
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == 1 && valid_id(&self.id),
            "unsupported note format or UUID"
        );
        ensure!(
            matches!(
                self.kind.as_str(),
                "source" | "inbox" | "knowledge" | "topic"
            ),
            "invalid kind"
        );
        ensure!(
            !self.title.trim().is_empty()
                && self.title.len() <= 2048
                && !self.title.contains(['\r', '\n', '\0']),
            "invalid title"
        );
        ensure!(
            self.body.len() <= 8 * 1024 * 1024 && !self.body.contains('\0'),
            "invalid body or larger than 8 MiB"
        );
        chrono::DateTime::parse_from_rfc3339(&self.updated)?;
        for a in &self.attachments {
            ensure!(
                valid_hash(&a.sha256)
                    && !a.name.is_empty()
                    && !a.name.contains(['/', '\\', ':', '\0'])
                    && a.name != ".."
                    && a.name != ".",
                "invalid attachment"
            );
        }
        for l in &self.links {
            ensure!(
                valid_id(&l.target) && !l.rel.trim().is_empty() && l.target != self.id,
                "invalid link"
            );
        }
        Ok(())
    }
    pub fn markdown(&self) -> Result<String> {
        self.validate()?;
        let mut v = serde_json::to_value(self)?;
        v.as_object_mut().unwrap().remove("body");
        Ok(format!(
            "---\n{}---\n{}",
            yaml_serde::to_string(&v)?,
            self.body
        ))
    }
    pub fn parse(raw: &str) -> Result<Self> {
        let raw = raw.replace("\r\n", "\n");
        let (yaml, body) = raw
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---\n"))
            .context("missing YAML front matter")?;
        let mut doc: Self = yaml_serde::from_str(yaml)?;
        doc.body = body.into();
        doc.validate()?;
        Ok(doc)
    }
}
