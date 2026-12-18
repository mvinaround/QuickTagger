use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};

fn component(tag: &str) -> String {
    let clean: String = tag
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    clean.trim_end_matches([' ', '.']).to_owned()
}

pub fn filename(
    fields: &crate::media::Fields,
    ext: &str,
    allow_title_only: bool,
) -> Result<String> {
    let title = component(&fields[0]);
    let artist = component(&fields[1]);
    ensure!(
        !title.is_empty() && (allow_title_only || !artist.is_empty()),
        "Artist and title are required"
    );
    let mut stem = if artist.is_empty() {
        title
    } else {
        format!("{artist} - {title}")
    };
    let limit = 255usize.saturating_sub(1 + ext.len());
    while stem.len() > limit {
        stem.pop();
    }
    let file = format!("{}.{}", stem.trim_end_matches([' ', '.']), ext);
    let reserved = file
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&reserved.as_str());
    ensure!(!reserved, "Reserved filename");
    Ok(file)
}
pub fn from_tags(path: &Path) -> Result<PathBuf> {
    let fields = crate::media::read(path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .context("Missing media extension")?;
    let file = filename(&fields, ext, false)?;
    let dest = path.with_file_name(file);
    if dest.as_os_str() == path.as_os_str() {
        return Ok(dest);
    }
    move_exclusive(path, &dest).with_context(|| format!("Cannot rename to {}", dest.display()))?;
    Ok(dest)
}
#[cfg(windows)]
pub(crate) fn move_exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    // MoveFileW fails if another file already occupies the target name.
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (src, dst) = (wide(src), wide(dst));
    if unsafe { MoveFileW(src.as_ptr(), dst.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(target_os = "macos")]
pub(crate) fn move_exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // RENAME_EXCL checks for collisions in the same operation as the rename.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
