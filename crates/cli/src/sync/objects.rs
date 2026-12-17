//! Content-addressed transfers, retried at chunk boundaries. Metadata travels
//! with the note even when the local per-project transfer limit is exceeded.

use super::{Api, Limits, auth, state_path};
use anyhow::{Result, ensure};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
use zhifu_core::{Attachment, Note, Vault, hash_reader};

const CHUNK: u64 = 1024 * 1024;

#[derive(Default, Serialize)]
pub(super) struct Transfers {
    uploaded: usize,
    downloaded: usize,
    skipped: BTreeSet<String>,
    missing: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Object {
    size: u64,
    received: u64,
    complete: bool,
}

impl Object {
    fn validate(&self, size: u64) -> Result<()> {
        ensure!(
            self.size == size
                && self.received <= size
                && ((self.complete && self.received == size)
                    || (!self.complete
                        && self.received < size
                        && self.received.is_multiple_of(CHUNK))),
            "服务器返回了不匹配的附件进度"
        );
        Ok(())
    }
}

impl Transfers {
    pub fn run<'a>(
        &mut self,
        v: &Vault,
        api: &Api,
        limits: &Limits,
        notes: impl Iterator<Item = &'a Note>,
        known: &mut BTreeSet<String>,
        allow_upload: bool,
    ) -> Result<()> {
        let mut selected = BTreeMap::new();
        for note in notes {
            for a in &note.attachments {
                if a.size > limits.bytes(&note.project) {
                    self.skipped.insert(a.sha256.clone());
                    continue;
                }
                if let Some(previous) = selected.insert(&a.sha256, a) {
                    ensure!(previous.size == a.size, "同一附件摘要声明了不同大小");
                }
            }
        }
        for (hash, a) in selected {
            self.skipped.remove(hash);
            let path = v.object(hash)?;
            let exists = path.try_exists()?;
            if exists {
                let meta = fs::symlink_metadata(&path)?;
                ensure!(
                    meta.is_file() && meta.len() == a.size,
                    "本地附件大小错误或非普通文件 {hash}"
                );
                if allow_upload && known.contains(hash) {
                    continue;
                }
                ensure!(
                    hash_reader(File::open(&path)?)? == *hash,
                    "本地附件损坏 {hash}"
                );
                // A historical restore may refer to a skipped cloud upload
                // which is still present and verified on the original device.
                if !allow_upload {
                    continue;
                }
            }
            let url = api.url(&format!("objects/{hash}"));
            let (status, data) = auth::fetch(api.http.get(format!("{url}/status")))?;
            let remote = if status == StatusCode::NOT_FOUND {
                None
            } else {
                let obj: Object = auth::response(status, &data)?;
                obj.validate(a.size)?;
                Some(obj)
            };
            if remote.as_ref().is_some_and(|r| r.complete) {
                if !exists {
                    download(v, api, &url, a, &path)?;
                    self.downloaded += 1;
                }
            } else if exists && allow_upload {
                upload(
                    api,
                    &url,
                    File::open(&path)?,
                    a.size,
                    remote.map_or(0, |r| r.received),
                )?;
                self.uploaded += 1;
            } else {
                self.missing.insert(hash.clone());
                continue;
            }
            known.insert(hash.clone());
            self.missing.remove(hash);
        }
        Ok(())
    }
}

fn upload(api: &Api, url: &str, mut f: File, size: u64, mut offset: u64) -> Result<()> {
    loop {
        f.seek(SeekFrom::Start(offset))?;
        let mut block = vec![0; (size - offset).min(CHUNK) as usize];
        f.read_exact(&mut block)?;
        let reply: Object = auth::get_json(
            api.http
                .put(url)
                .query(&[("size", size), ("offset", offset)])
                .body(block),
        )?;
        reply.validate(size)?;
        if reply.complete {
            return Ok(());
        }
        ensure!(reply.received > offset, "服务器未确认上传");
        offset = reply.received;
    }
}

fn download(v: &Vault, api: &Api, url: &str, a: &Attachment, path: &Path) -> Result<()> {
    let temp = state_path(v).join("downloads");
    fs::create_dir_all(&temp)?;
    let part = temp.join(format!("{}.part", a.sha256));
    ensure!(!part.is_symlink(), "不能通过符号链接写入附件");
    let mut f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&part)?;
    let len = f.metadata()?.len().min(a.size);
    // A killed process may have written only part of a chunk. Rewind to the
    // last known boundary and always verify the full file before publishing.
    let mut offset = if len == a.size {
        len
    } else {
        len / CHUNK * CHUNK
    };
    f.set_len(offset)?;
    f.seek(SeekFrom::Start(offset))?;
    while offset < a.size {
        let (status, data) = auth::fetch(api.http.get(url).query(&[("offset", offset)]))?;
        ensure!(
            status == StatusCode::OK && data.len() as u64 == (a.size - offset).min(CHUNK),
            "下载中断或分块长度错误，请重试"
        );
        f.write_all(&data)?;
        offset += data.len() as u64;
    }
    f.sync_all()?;
    drop(f);
    if hash_reader(File::open(&part)?)? != a.sha256 {
        fs::remove_file(&part)?;
        anyhow::bail!("下载附件校验失败，未写入正式对象库");
    }
    fs::create_dir_all(path.parent().unwrap())?;
    fs::rename(part, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thresholds_and_progress() {
        let mut limits = Limits::default();
        limits.projects.insert("paper".into(), 3);
        assert_eq!(limits.bytes("paper"), 3 * CHUNK);
        assert_eq!(limits.bytes("other"), 64 * CHUNK);
        let mut obj = Object {
            size: CHUNK + 1,
            received: CHUNK,
            complete: false,
        };
        assert!(obj.validate(CHUNK + 1).is_ok());
        obj.received -= 1;
        assert!(obj.validate(CHUNK + 1).is_err());
        obj.complete = true;
        assert!(obj.validate(CHUNK + 1).is_err());
    }
}
