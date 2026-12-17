//! Only this portable projection can enter private history exchange.
//! Locators refer to evidence positions, never machine-specific paths.
use super::*;
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Record {
    pub schema: u32,
    pub kind: String,
    pub project: String,
    pub title: String,
    pub summary: String,
    pub fingerprint: String,
    pub origin: String,
    pub repo: String,
    pub commit: String,
    pub locator: String,
    pub observed: String,
    pub run: String,
    pub conditions: String,
    pub status: String,
    pub params: BTreeMap<String, String>,
    pub tags: Vec<String>,
    pub links: Vec<Link>,
}

impl Record {
    pub fn id(&self) -> String {
        // Hash the typed record, not JSONB's choice of object key ordering.
        sha(serde_json::to_vec(self).expect("record is serializable"))
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == 1
                && matches!(
                    self.kind.as_str(),
                    "evidence"
                        | "experiment"
                        | "decision"
                        | "claim"
                        | "route"
                        | "paper"
                        | "feedback"
                        | "memory"
                        | "opportunity"
                        | "handoff"
                        | "verification"
                ),
            "unsupported research record"
        );
        ensure!(
            valid_hash(&self.fingerprint)
                && valid_hash(&self.origin)
                && (self.repo.is_empty() || valid_hash(&self.repo)),
            "invalid research fingerprint"
        );
        ensure!(
            self.commit.is_empty()
                || ((7..=64).contains(&self.commit.len())
                    && self.commit.bytes().all(|b| b.is_ascii_hexdigit())),
            "invalid commit"
        );
        ensure!(
            !self.project.trim().is_empty()
                && self.project.len() <= 180
                && !self.project.contains(['/', '\\'])
                && !self.title.trim().is_empty()
                && self.title.len() <= 768
                && !self.summary.trim().is_empty()
                && self.summary.len() <= 8192
                && self.locator.len() <= 512
                && self.observed.len() <= 96
                && self.run.len() <= 256
                && (self.kind != "experiment" || !self.run.trim().is_empty()),
            "invalid project, summary or run identity"
        );
        ensure!(
            self.params.len() <= 128
                && self.tags.len() <= 64
                && self.links.len() <= 128
                && serde_json::to_vec(self)?.len() <= 32768,
            "record exceeds exchange limits"
        );
        static PRIVATE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)(?:^|[\s\x22'=(,，：])(?:/[a-z0-9_.-]+/|[a-z]:[/\\]|\.{1,2}[/\\])|[\w.+-]+@[\w.-]+\.[a-z]{2,}|(?:\b(?:private[_-]?(?:only|marker)|do[_-]?not[_-]?share)\b|\[private\]|禁止同步|禁止上传|仅限本机)").unwrap()
        });
        for field in [
            &self.title,
            &self.project,
            &self.summary,
            &self.locator,
            &self.observed,
            &self.run,
            &self.conditions,
            &self.status,
        ]
        .into_iter()
        .chain(self.tags.iter())
        .chain(self.params.keys())
        .chain(self.params.values())
        .chain(self.links.iter().map(|x| &x.rel))
        {
            ensure!(
                !field.contains('\0') && !sensitive(field) && !PRIVATE.is_match(field),
                "non-portable or sensitive research data"
            );
        }
        for (key, val) in &self.params {
            ensure!(
                !sensitive(&format!("{key}={val}")),
                "sensitive experiment parameter"
            );
        }
        for l in &self.links {
            ensure!(
                valid_hash(&l.target) && !l.rel.trim().is_empty() && l.rel.len() <= 96,
                "invalid research relation"
            );
        }
        Ok(())
    }
}

impl Vault {
    // Research summaries live in a separate namespace. Note::all and legacy sync
    // never enumerate it. A record is immutable and its ID covers the entire body.
    fn read_record(path: &Path) -> Result<Record> {
        ensure!(path.symlink_metadata()?.is_file(), "invalid research entry");
        let raw = fs::read_to_string(path)?;
        let (meta, summary) = raw
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---\n"))
            .context("invalid research Markdown")?;
        let mut record: Record = serde_json::from_str(meta)?;
        record.summary = summary.to_owned();
        record.validate()?;
        ensure!(
            path.file_stem().and_then(|x| x.to_str()) == Some(record.id().as_str()),
            "research document changed outside Zhifu"
        );
        Ok(record)
    }
    pub fn records(&self) -> Result<Vec<Record>> {
        let dir = self.root.join("vault/research");
        if !dir.try_exists()? {
            return Ok(Vec::new());
        }
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "invalid research directory"
        );
        let mut rows = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|x| x == "md") {
                rows.push(Self::read_record(&path)?);
            }
        }
        rows.sort_by_cached_key(Record::id);
        Ok(rows)
    }
    pub fn append_records(&self, records: Vec<Record>) -> Result<usize> {
        let dir = self.root.join("vault/research");
        fs::create_dir_all(&dir)?;
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "invalid research directory"
        );
        let mut batch = BTreeMap::new();
        for r in records {
            r.validate()?;
            let id = r.id();
            let path = dir.join(format!("{id}.md"));
            if path.try_exists()? {
                ensure!(Self::read_record(&path)? == r, "research ID collision");
            } else {
                batch.insert(id, r);
            }
        }
        let count = batch.len();
        if count > 0 {
            let records: Vec<_> = batch.into_values().collect();
            atomic(
                &self.root.join("state/research.pending"),
                serde_json::to_vec(&records)?,
            )?;
            self.finish_records(records)?;
        }
        Ok(count)
    }
    pub(crate) fn finish_records(&self, records: Vec<Record>) -> Result<()> {
        let mut names = vec![];
        for mut r in records {
            r.validate()?;
            let name = format!("research/{}.md", r.id());
            let path = self.root.join("vault").join(&name);
            ensure!(
                path.parent().unwrap().symlink_metadata()?.is_dir(),
                "invalid research directory"
            );
            if path.try_exists()? {
                ensure!(Self::read_record(&path)? == r, "research record mismatch");
            } else {
                let summary = std::mem::take(&mut r.summary);
                let mut meta = serde_json::to_value(&r)?;
                meta.as_object_mut().unwrap().remove("summary");
                atomic(&path, format!("---\n{meta}\n---\n{summary}"))?;
            }
            names.push(name);
        }
        for chunk in names.chunks(100) {
            let mut args = vec!["add", "-f", "--"];
            args.extend(chunk.iter().map(String::as_str));
            self.git(&args)?;
            let mut diff = vec!["diff", "--cached", "--name-only", "--"];
            diff.extend(chunk.iter().map(String::as_str));
            if !self.git(&diff)?.trim().is_empty() {
                let mut cmd = vec!["commit", "-qm", "Append research evidence", "--only", "--"];
                cmd.extend(chunk.iter().map(String::as_str));
                self.git(&cmd)?;
                self.update_index(&[])?;
            }
        }
        fs::remove_file(self.root.join("state/research.pending"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_only() {
        let mut r = Record {
            schema: 1,
            kind: "paper".into(),
            project: "p".into(),
            title: "t".into(),
            summary: "short".into(),
            origin: sha("1"),
            fingerprint: sha("2"),
            ..Default::default()
        };
        r.validate().unwrap();
        assert_eq!(
            r.id(),
            serde_json::from_value::<Record>(serde_json::to_value(&r).unwrap())
                .unwrap()
                .id()
        );
        for s in [
            "/tmp/project/data",
            r"C:\Users\test",
            "a@example.org",
            "[private] 不可上传",
            "api_key = secret",
        ] {
            r.locator = s.into();
            assert!(r.validate().is_err());
        }
        r.locator.clear();
        r.params
            .insert("password".into(), "not-for-exchange".into());
        assert!(r.validate().is_err());
    }
}
