use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub fn cache_key(id: &str) -> String {
    format!("{:x}", Sha256::digest(id.as_bytes()))
}

pub fn filename(raw: &str) -> String {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name = String::new();
    for c in leaf.trim().trim_matches('.').chars() {
        if name.len() + c.len_utf8() > 180 {
            break;
        }
        name.push(
            if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            },
        );
    }
    if name.trim().is_empty() {
        "attachment".into()
    } else {
        name
    }
}

// create_new also refuses existing symlinks. On a failed copy, remove only the file we created.
pub fn write_new(dir: &Path, name: &str, mut source: impl Read) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let safe = filename(name);
    let base = Path::new(&safe);
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("attachment");
    let ext = base
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))
        .unwrap_or_default();
    for seq in 0_u32.. {
        let target = dir.join(if seq == 0 {
            safe.clone()
        } else {
            format!("{stem} ({seq}){ext}")
        });
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut f) => {
                if let Err(e) = io::copy(&mut source, &mut f).and_then(|_| f.sync_all()) {
                    drop(f);
                    let _ = fs::remove_file(&target);
                    return Err(e);
                }
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("无法生成唯一文件名"))
}

// ---- Staged compose attachments -------------------------------------------------------
//
// A file picked in the compose window is written here once and referred to by a token from
// then on. Before this, every draft autosave carried all attachments as base64 through IPC
// and rewrote them into the database.

static STAGING_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_staging_dir(dir: PathBuf) {
    let _ = STAGING_DIR.set(dir);
}

fn staged_path(id: &str) -> Result<PathBuf, String> {
    // The token comes back from the window; accept nothing that is not one of our UUIDs.
    let id = uuid::Uuid::parse_str(id).map_err(|_| "附件标识无效".to_string())?;
    let dir = STAGING_DIR.get().ok_or("附件暂存目录尚未就绪")?;
    Ok(dir.join(id.as_hyphenated().to_string()))
}

/// Stores the bytes and returns the token that stands for them.
pub fn stage(bytes: &[u8]) -> Result<String, String> {
    Ok(stage_reader(bytes)?.staged_id)
}

pub fn stage_reader(mut source: impl Read) -> Result<crate::models::StagedAttachment, String> {
    let id = uuid::Uuid::new_v4().as_hyphenated().to_string();
    let dest = staged_path(&id)?;
    let dir = dest.parent().ok_or("附件暂存目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{id}.part"));
    let written = (|| -> io::Result<u64> {
        let mut file = fs::File::create_new(&tmp)?;
        let size = io::copy(&mut source, &mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest)?;
        Ok(size)
    })()
    .map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("暂存附件失败: {e}")
    })?;
    Ok(crate::models::StagedAttachment {
        staged_id: id,
        size: written as i64,
    })
}

pub fn discard_staged(id: &str) {
    if let Ok(path) = staged_path(id) {
        let _ = fs::remove_file(path);
    }
}

/// The attachment's bytes as base64, whether it is inline or staged.
pub fn attachment_base64(att: &crate::models::ComposeAttachment) -> Result<String, String> {
    use base64::Engine;
    match att.staged_id.as_deref() {
        Some(id) if att.data_base64.is_empty() => {
            let bytes = fs::read(staged_path(id)?)
                .map_err(|e| format!("附件「{}」的文件已无法读取: {e}", att.filename))?;
            Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
        _ => Ok(att.data_base64.clone()),
    }
}

pub(crate) fn attachment_size(att: &crate::models::ComposeAttachment) -> Result<u64, String> {
    if let Some(id) = att.staged_id.as_deref().filter(|_| att.data_base64.is_empty()) {
        return fs::metadata(staged_path(id)?)
            .map(|meta| meta.len())
            .map_err(|e| format!("附件「{}」的文件已无法读取: {e}", att.filename));
    }
    Ok((att.data_base64.trim_end_matches('=').len() as u64 * 3) / 4)
}

/// The request with every staged attachment loaded, ready to hand to SMTP or a provider API.
/// Borrows the original when there is nothing to load.
pub fn hydrated(
    req: &crate::models::ComposeRequest,
) -> Result<std::borrow::Cow<'_, crate::models::ComposeRequest>, String> {
    if !req
        .attachments
        .iter()
        .any(|a| a.staged_id.is_some() && a.data_base64.is_empty())
    {
        return Ok(std::borrow::Cow::Borrowed(req));
    }
    let mut full = req.clone();
    for att in &mut full.attachments {
        att.data_base64 = attachment_base64(att)?;
    }
    Ok(std::borrow::Cow::Owned(full))
}

/// Removes staged files that no stored message refers to any more. Files younger than a day
/// are kept: they may belong to a compose window that has not saved yet.
pub fn sweep_staged(referenced: &std::collections::HashSet<String>) {
    let Some(dir) = STAGING_DIR.get() else { return };
    let Ok(entries) = fs::read_dir(dir) else { return };
    let day = std::time::Duration::from_secs(24 * 3600);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old && !referenced.contains(&name) {
            let _ = fs::remove_file(entry.path());
        }
    }
}
