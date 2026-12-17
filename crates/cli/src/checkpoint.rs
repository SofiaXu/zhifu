//! Offline upgrade snapshot. Old builds ignore research/ and the optional local databases.
//! Never copy session tokens, team indexes or a live recipe execution grant.
use super::*;
use std::{fs, path::Path};
use zhifu_core::{atomic, hash_reader};
fn copy(src: &Path, dst: &Path) -> Result<u64> {
    let stat = src.symlink_metadata()?;
    if stat.is_file() {
        fs::create_dir_all(dst.parent().unwrap())?;
        ensure!(!dst.try_exists()?, "snapshot target exists");
        fs::copy(src, dst)?;
        ensure!(
            hash_reader(fs::File::open(src)?)? == hash_reader(fs::File::open(dst)?)?,
            "snapshot verification failed"
        );
        return Ok(1);
    }
    ensure!(
        stat.is_dir(),
        "snapshots cannot follow links or copy special files"
    );
    fs::create_dir_all(dst)?;
    let mut total = 0;
    for item in fs::read_dir(src)? {
        let item = item?;
        total += copy(&item.path(), &dst.join(item.file_name()))?;
    }
    Ok(total)
}
pub fn run(v: &Vault, to: PathBuf) -> Result<Value> {
    v.verify_sources()?;
    let notes = v.all()?.len();
    let records = v.records()?.len();
    let dst = std::path::absolute(to)?;
    let parent = dst.parent().context("invalid snapshot target")?;
    ensure!(
        parent.is_dir()
            && !dst.try_exists()?
            && !parent.canonicalize()?.starts_with(v.root.canonicalize()?),
        "choose a new sibling directory outside the data root"
    );
    let tmp = tempfile::Builder::new()
        .prefix(".zhifu-upgrade-")
        .tempdir_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700))?;
    }
    let mut files = 0;
    for rel in [
        "vault",
        "objects",
        "config.toml",
        "state/format",
        "state/sync-v1/limits.json",
        "state/sync-v1/progress.json",
        "local/catalog",
        "local/imports",
        "local/evidence",
        "local/verification/runs",
    ] {
        let src = v.root.join(rel);
        if src.try_exists()? {
            files += copy(&src, &tmp.path().join(rel))?;
        }
    }
    fs::create_dir_all(tmp.path().join("index"))?;
    let verified = Vault::open(tmp.path().into())?;
    ensure!(
        verified.reindex()? == notes
            && verified.records()?.len() == records
            && verified.head()? == v.head()?,
        "snapshot recovery failed"
    );
    let report = json!({"schema":1,"notes":notes,"records":records,"head":v.head()?,"verified_files":files,"created":now()});
    atomic(
        &tmp.path().join("state/checkpoint.json"),
        serde_json::to_vec(&report)?,
    )?;
    drop(verified);
    fs::rename(tmp.path(), &dst)?;
    Ok(report)
}
