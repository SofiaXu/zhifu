use super::*;
use std::{collections::HashSet, fs::File, path::PathBuf, process::Command};

const KINDS: [(&str, &str); 4] = [
    ("source", "sources"),
    ("inbox", "inbox"),
    ("knowledge", "knowledge"),
    ("topic", "topics"),
];
pub struct Vault {
    pub root: PathBuf,
    _lock: File,
}
#[derive(Serialize, Deserialize)]
struct Change {
    tx: String,
    reason: String,
    time: String,
    notes: Vec<Note>,
}

fn directory(kind: &str) -> Result<&'static str> {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, d)| *d)
        .context("invalid note kind")
}
impl Vault {
    pub fn init(root: PathBuf) -> Result<Self> {
        if root.is_dir() && !root.join("state/format").is_file() {
            ensure!(
                fs::read_dir(&root)?.next().is_none(),
                "choose an empty, dedicated data directory"
            );
        }
        fs::create_dir_all(&root)?;
        let v = Self::lock(root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if !v.root.join("state/format").exists() {
                fs::set_permissions(&v.root, fs::Permissions::from_mode(0o700))?;
            }
        }
        if v.root.join("state/format").exists() {
            v.check_format()?;
            v.recover()?;
            return Ok(v);
        }
        let base = v.root.join("vault");
        ensure!(
            !base.exists() || fs::read_dir(&base)?.next().is_none(),
            "existing vault without version marker, refusing initialization"
        );
        for d in ["vault", "objects", "index", "state"] {
            fs::create_dir_all(v.root.join(d))?;
        }
        v.git(&["init", "-q", "-b", "main"])?;
        for (_, d) in KINDS {
            fs::create_dir_all(base.join(d))?;
        }
        fs::create_dir_all(base.join("journal"))?;
        atomic(&base.join(".gitattributes"), "*.md text eol=lf\n")?;
        v.git(&["add", "--", ".gitattributes"])?;
        v.git(&["commit", "-qm", "Initialize Zhifu vault"])?;
        if !v.root.join("config.toml").exists() {
            atomic(&v.root.join("config.toml"), "schema = 1\n")?;
        }
        atomic(&v.root.join("state/format"), "1\n")?;
        v.reindex()?;
        Ok(v)
    }
    fn lock(root: PathBuf) -> Result<Self> {
        #[cfg(target_os = "linux")]
        if std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .unwrap_or_default()
            .to_lowercase()
            .contains("microsoft")
        {
            ensure!(
                !root.canonicalize()?.starts_with("/mnt"),
                "Use the Windows zhifu.exe bridge for a Windows vault"
            );
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join(".lock"))?;
        lock.lock()?;
        Ok(Self { root, _lock: lock })
    }
    pub fn open(root: PathBuf) -> Result<Self> {
        ensure!(root.join("state/format").is_file(), "Run zhifu init first");
        let v = Self::lock(root)?;
        v.check_format()?;
        v.recover()?;
        Ok(v)
    }
    /// Source snapshots may only be appended through a transaction.
    pub fn verify_sources(&self) -> Result<()> {
        let status = self.git(&[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            "sources",
        ])?;
        ensure!(
            status.is_empty(),
            "source files changed outside Zhifu; compare vault/sources with Git HEAD before continuing"
        );
        Ok(())
    }
    fn check_format(&self) -> Result<()> {
        ensure!(
            fs::read_to_string(self.root.join("state/format"))?.trim() == "1",
            "unsupported vault format"
        );
        ensure!(
            self.root.join("vault/.git").is_dir(),
            "missing vault history"
        );
        Ok(())
    }
    pub(crate) fn git(&self, args: &[&str]) -> Result<String> {
        let mut cmd = Command::new("git");
        cmd.current_dir(self.root.join("vault"))
            .args([
                "--no-pager",
                "--literal-pathspecs",
                "-c",
                "user.name=Zhifu",
                "-c",
                "user.email=zhifu@localhost",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.hooksPath=.git/zhifu-no-hooks",
            ])
            .args(args);
        for k in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_COMMON_DIR",
            "GIT_PREFIX",
        ] {
            cmd.env_remove(k);
        }
        let r = cmd.output().context("Git is required for the vault")?;
        ensure!(
            r.status.success(),
            "git: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        Ok(String::from_utf8(r.stdout)?)
    }
    pub fn head(&self) -> Result<String> {
        Ok(self.git(&["rev-parse", "HEAD"])?.trim().into())
    }
    pub(crate) fn git_parent(&self) -> Result<String> {
        Ok(self.git(&["rev-parse", "HEAD^"])?.trim().into())
    }
    fn locate(&self, id: &str) -> Result<Option<String>> {
        ensure!(valid_id(id), "invalid note id");
        for (_, d) in KINDS {
            let name = format!("{d}/{id}.md");
            if self.root.join("vault").join(&name).is_file() {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }
    pub fn get(&self, id: &str) -> Result<Note> {
        let rel = self.locate(id)?.context("note not found")?;
        let n = Note::parse(&fs::read_to_string(self.root.join("vault").join(&rel))?)?;
        ensure!(
            n.id == id && rel.starts_with(directory(&n.kind)?),
            "identity mismatch"
        );
        Ok(n)
    }
    pub fn all(&self) -> Result<Vec<Note>> {
        let mut out = vec![];
        let mut ids = HashSet::new();
        for (k, d) in KINDS {
            for f in fs::read_dir(self.root.join("vault").join(d))? {
                let f = f?;
                let p = f.path();
                if p.extension().is_none_or(|s| s != "md") {
                    continue;
                }
                ensure!(f.file_type()?.is_file(), "not a regular document");
                let n = Note::parse(&fs::read_to_string(&p)?)
                    .with_context(|| p.display().to_string())?;
                ensure!(
                    n.kind == k
                        && p.file_stem().unwrap() == n.id.as_str()
                        && ids.insert(n.id.clone()),
                    "misplaced or duplicate document: {}",
                    p.display()
                );
                out.push(n);
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
    pub fn history(&self, id: &str) -> Result<String> {
        let p = self.locate(id)?.context("unknown note")?;
        self.git(&["log", "--format=%H %cI %s", "--", &p])
    }
    pub fn at(&self, id: &str, rev: &str) -> Result<Note> {
        ensure!(
            (7..=64).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid revision"
        );
        let p = self.locate(id)?.context("unknown note")?;
        Note::parse(&self.git(&["show", &format!("{rev}:{p}")])?)
    }
    pub fn object(&self, hash: &str) -> Result<PathBuf> {
        ensure!(valid_hash(hash), "invalid SHA-256");
        Ok(self.root.join("objects").join(&hash[..2]).join(hash))
    }
    pub fn attach(&self, name: &str, mut data: impl Read) -> Result<Attachment> {
        let mut t = tempfile::NamedTempFile::new_in(self.root.join("objects"))?;
        let size = std::io::copy(&mut data, &mut t)?;
        t.as_file().sync_all()?;
        let sha256 = hash_reader(t.reopen()?)?;
        let p = self.object(&sha256)?;
        fs::create_dir_all(p.parent().unwrap())?;
        if !p.exists() || hash_reader(File::open(&p)?)? != sha256 {
            t.persist(&p)?;
        }
        Ok(Attachment {
            name: name.into(),
            size,
            sha256,
        })
    }
    pub fn apply(&self, notes: Vec<Note>, reason: &str) -> Result<()> {
        if notes.is_empty() {
            return Ok(());
        }
        ensure!(
            self.git(&["diff", "--cached", "--name-only"])?.is_empty(),
            "vault has independently staged changes; resolve them before writing"
        );
        let mut ids = HashSet::new();
        let mut manual = vec![];
        for n in &notes {
            n.validate()?;
            ensure!(ids.insert(n.id.clone()), "duplicate change");
            if let Some(rel) = self.locate(&n.id)? {
                let old = self.get(&n.id)?;
                ensure!(n.kind == old.kind, "kind is immutable");
                ensure!(old.kind != "source" || &old == n, "source is immutable");
                manual.push(rel);
            }
        }
        for chunk in manual.chunks(128) {
            let mut args = vec!["diff", "--name-only", "HEAD", "--"];
            args.extend(chunk.iter().map(String::as_str));
            let dirty = self.git(&args)?;
            if !dirty.trim().is_empty() {
                ensure!(
                    !dirty.lines().any(|p| p.starts_with("sources/")),
                    "source modified outside vault"
                );
                let mut args = vec!["commit", "-qm", "Preserve local edits", "--"];
                args.extend(dirty.lines());
                self.git(&args)?;
            }
        }
        let change = Change {
            tx: Uuid::new_v4().to_string(),
            time: now(),
            reason: reason.into(),
            notes,
        };
        atomic(
            &self.root.join("state/pending.json"),
            serde_json::to_vec(&change)?,
        )?;
        self.finish(change)
    }
    fn recover(&self) -> Result<()> {
        let research = self.root.join("state/research.pending");
        if research.exists() {
            self.finish_records(serde_json::from_slice(&fs::read(research)?)?)?;
        }
        let p = self.root.join("state/pending.json");
        if p.exists() {
            self.finish(serde_json::from_slice(&fs::read(p)?)?)?;
        }
        Ok(())
    }
    fn finish(&self, c: Change) -> Result<()> {
        ensure!(valid_id(&c.tx), "corrupt transaction");
        let base = self.root.join("vault");
        let entry = format!("journal/{}.md", c.tx);
        let mut log = format!("# {}\n\n{}\n\n", c.reason, c.time);
        let mut names = vec![entry.clone()];
        for n in &c.notes {
            let rel = format!("{}/{}.md", directory(&n.kind)?, n.id);
            let content = n.markdown()?;
            atomic(&base.join(&rel), content.as_bytes())?;
            log += &format!("- {} {}\n", n.id, sha(&content));
            names.push(rel);
        }
        atomic(&base.join(entry), log)?;
        // Only stage the files in this operation. A crash after commit replays an identical journal.
        for chunk in names.chunks(128) {
            let mut args = vec!["add", "-f", "--"];
            args.extend(chunk.iter().map(String::as_str));
            self.git(&args)?;
        }
        if !self
            .git(&["diff", "--cached", "--name-only"])?
            .trim()
            .is_empty()
        {
            self.git(&["commit", "-qm", &c.reason])?;
        }
        fs::remove_file(self.root.join("state/pending.json"))?;
        self.update_index(&c.notes)
    }
}
