use anyhow::{Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
};
static WRITER: Mutex<()> = Mutex::new(());
pub fn path() -> Result<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA unavailable")?);
    #[cfg(not(windows))]
    let base =
        PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?).join("Library/Logs");
    Ok(base
        .join("QuickTagger")
        .join("logs")
        .join("quicktagger.log"))
}
pub fn write(message: &str) -> Result<()> {
    let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let path = path()?;
    fs::create_dir_all(path.parent().unwrap())?;
    if fs::metadata(&path).is_ok_and(|m| m.len() > 4_000_000) {
        let prior = path.with_extension("previous.log");
        if prior.exists() {
            fs::remove_file(&prior)?;
        }
        fs::rename(&path, prior)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let safe = message
        .split_whitespace()
        .map(|s| {
            if s.contains("://") {
                "[URL omitted]"
            } else {
                s
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    writeln!(
        f,
        "{} [{}] {safe}",
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        std::process::id()
    )?;
    Ok(())
}
pub fn open() -> Result<()> {
    let path = path()?;
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("notepad.exe");
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new("/usr/bin/open");
    cmd.arg(path).spawn()?;
    Ok(())
}
