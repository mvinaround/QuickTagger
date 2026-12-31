use anyhow::{ensure, Context, Result};
#[cfg(windows)]
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
pub const TOOLS: [&str; 4] = ["yt-dlp", "ffmpeg", "ffprobe", "ffplay"];
pub fn app_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").context("Missing local application data folder")?,
    );
    #[cfg(not(windows))]
    let base = PathBuf::from(std::env::var_os("HOME").context("Missing home folder")?)
        .join("Library/Application Support");
    Ok(base.join("QuickTagger"))
}
fn root() -> Result<PathBuf> {
    Ok(app_dir()?.join("tools"))
}
fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
fn active(root: &Path) -> Option<PathBuf> {
    let value = fs::read_to_string(root.join("active")).ok()?;
    let name = value.trim();
    (name.starts_with("tools-") && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        .then(|| root.join(name))
}
pub fn managed() -> Option<PathBuf> {
    active(&root().ok()?)
}
pub fn resolve(name: &str) -> PathBuf {
    let exe = executable(name);
    managed()
        .into_iter()
        .chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter(|p| p.is_absolute()),
        )
        .map(|p| p.join(&exe))
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("__quicktagger_missing_tool__").join(exe))
}
pub fn raw_command(path: &Path) -> Command {
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
fn verify(name: &str, path: &Path) -> Result<String> {
    let result = raw_command(path)
        .arg(if name == "yt-dlp" {
            "--version"
        } else {
            "-version"
        })
        .output()
        .with_context(|| format!("Cannot run {name}"))?;
    ensure!(
        result.status.success(),
        "{name} failed its version check: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8_lossy(&result.stdout);
    Ok(text
        .split_whitespace()
        .nth(if name == "yt-dlp" { 0 } else { 2 })
        .unwrap_or("unknown")
        .to_owned())
}

#[derive(Default)]
pub struct Report {
    pub updates: bool,
    pub lines: Vec<String>,
}

fn version(text: &str) -> Option<Vec<u32>> {
    let text = text
        .trim()
        .trim_start_matches(['v', 'n'])
        .split(['-', '+'])
        .next()?;
    let mut numbers = text
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if numbers.len() < 2 {
        return None;
    }
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    Some(numbers)
}

#[cfg(target_os = "macos")]
fn mac_package(name: &str) -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };
    format!("https://ffmpeg.martin-riedl.de/redirect/latest/macos/{arch}/release/{name}.zip")
}

fn latest(name: &str) -> Result<String> {
    let agent = ureq::AgentBuilder::new()
        .user_agent("QuickTagger")
        .timeout(Duration::from_secs(10))
        .redirects(0)
        .build();
    #[cfg(target_os = "macos")]
    if name == "ffmpeg" {
        // Inspect the release redirect without downloading the archive.
        let response = agent.get(&mac_package("ffmpeg")).call()?;
        let location = response
            .header("Location")
            .context("Missing FFmpeg release redirect")?;
        return Ok(location
            .rsplit('/')
            .nth(1)
            .and_then(|v| v.split_once('_'))
            .context("Missing macOS release version")?
            .1
            .to_owned());
    }
    let repo = if name == "yt-dlp" {
        "yt-dlp/yt-dlp"
    } else {
        "GyanD/codexffmpeg"
    };
    let data: serde_json::Value = agent
        .get(&format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .call()?
        .into_json()?;
    Ok(data["tag_name"]
        .as_str()
        .context("Missing release version")?
        .to_owned())
}

pub fn check_tools() -> (Vec<String>, Vec<(&'static str, String)>) {
    let mut missing = vec![];
    let mut versions = vec![];
    for name in TOOLS {
        match verify(name, &resolve(name)) {
            Ok(v) if matches!(name, "yt-dlp" | "ffmpeg") => versions.push((name, v)),
            Ok(_) => {}
            Err(_) => missing.push(name.to_owned()),
        }
    }
    (missing, versions)
}

pub fn compare(versions: Vec<(&'static str, String)>) -> Report {
    let mut report = Report::default();
    for (name, installed) in versions {
        let display = if name == "ffmpeg" { "FFmpeg" } else { name };
        let installed = installed.split('-').next().unwrap_or(&installed);
        let line = match latest(name) {
            Ok(tag) => match (version(installed), version(&tag)) {
                (Some(local), Some(remote)) if remote > local => {
                    report.updates = true;
                    format!("{display} {installed} · Update available ({tag})")
                }
                (Some(_), Some(_)) => format!("{display} {installed} · Up to date"),
                _ => {
                    format!("{display} {installed} · Latest release {tag} (comparison unavailable)")
                }
            },
            Err(e) => {
                let _ = crate::diagnostics::write(&format!("{display} update check failed: {e:#}"));
                format!("{display} {installed} · Could not check for updates")
            }
        };
        report.lines.push(line);
    }
    report
}
#[cfg(windows)]
fn asset(agent: &ureq::Agent, repo: &str, suffix: &str) -> Result<(String, String)> {
    let data: Value = agent
        .get(&format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .call()?
        .into_json()?;
    let a = data["assets"]
        .as_array()
        .context("Missing release assets")?
        .iter()
        .find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix)))
        .context("Latest release has no matching binary")?;
    Ok((
        a["browser_download_url"]
            .as_str()
            .context("Missing download link")?
            .into(),
        a["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("Missing release SHA-256")?
            .into(),
    ))
}
fn fetch(
    response: ureq::Response,
    hash: &str,
    dest: &Path,
    label: &str,
    progress: &impl Fn(String),
) -> Result<()> {
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256 for {label}"
    );
    let mut reader = response.into_reader();
    let mut output = fs::File::create(dest)?;
    let mut digest = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    let mut last = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total < 600_000_000, "Unexpected download size for {label}");
        output.write_all(&buf[..n])?;
        digest.update(&buf[..n]);
        if total - last >= 4_194_304 {
            progress(format!("Downloading {label} · {} MiB", total / 1_048_576));
            last = total;
        }
    }
    ensure!(
        format!("{:x}", digest.finalize()).eq_ignore_ascii_case(hash),
        "Checksum mismatch for {label}"
    );
    Ok(())
}
fn unpack(zip: &Path, bin: &Path, names: &[&str]) -> Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(zip)?)?;
    for &name in names {
        let exe = executable(name);
        let index = (0..archive.len())
            .find(|&i| {
                archive.by_index(i).is_ok_and(|e| {
                    !e.is_dir()
                        && !e.name().starts_with("__MACOSX/")
                        && e.name().rsplit('/').next() == Some(&exe)
                })
            })
            .with_context(|| format!("{exe} missing from archive"))?;
        let mut entry = archive.by_index(index)?;
        ensure!(entry.size() < 600_000_000, "Unexpected executable size");
        std::io::copy(&mut entry, &mut fs::File::create(bin.join(exe))?)?;
    }
    Ok(())
}
pub fn install(progress: impl Fn(String)) -> Result<()> {
    install_in(&root()?, progress)
}
fn install_in(root: &Path, progress: impl Fn(String)) -> Result<()> {
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new().prefix("tools-").tempdir_in(root)?;
    let tmp = tempfile::tempdir_in(root)?;
    let bin = stage.path();
    let agent = ureq::AgentBuilder::new()
        .user_agent("QuickTagger/0.1")
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build();
    progress("Finding the latest yt-dlp release…".into());
    let name = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp_macos"
    };
    let base = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
    let manifest = agent
        .get(&format!("{base}/SHA2-256SUMS"))
        .call()?
        .into_string()?;
    let hash = manifest
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let digest = parts.next()?;
            (parts.next() == Some(name)).then_some(digest)
        })
        .context("yt-dlp release manifest is missing the platform checksum")?;
    let url = format!("{base}/{name}");
    fetch(
        agent.get(&url).call()?,
        hash,
        &bin.join(executable("yt-dlp")),
        "yt-dlp",
        &progress,
    )?;
    let zip = tmp.path().join("ffmpeg.zip");
    progress("Finding the latest FFmpeg release…".into());
    #[cfg(windows)]
    {
        let (url, hash) = asset(&agent, "GyanD/codexffmpeg", "-essentials_build.zip")?;
        fetch(agent.get(&url).call()?, &hash, &zip, "FFmpeg", &progress)?;
        progress("Extracting FFmpeg, FFprobe and FFplay…".into());
        unpack(&zip, bin, &TOOLS[1..])?;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        for &name in &TOOLS[1..] {
            let url = mac_package(name);
            let response = agent.get(&url).call()?;
            let hash_url = format!("{}.sha256", response.get_url());
            let checksum = agent.get(&hash_url).call()?.into_string()?;
            fetch(
                response,
                checksum
                    .split_whitespace()
                    .next()
                    .context("Empty FFmpeg checksum")?,
                &zip,
                name,
                &progress,
            )?;
            unpack(&zip, bin, &[name])?;
        }
        for name in TOOLS {
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755))?;
        }
    }
    progress("Checking installed tools…".into());
    for name in TOOLS {
        verify(name, &bin.join(executable(name)))?;
    }
    let mut pointer = tempfile::NamedTempFile::new_in(root)?;
    pointer.write_all(
        bin.file_name()
            .unwrap()
            .to_str()
            .context("Invalid tools directory")?
            .as_bytes(),
    )?;
    let saved = stage.keep();
    if let Err(e) = pointer.persist(root.join("active")) {
        let _ = fs::remove_dir_all(saved);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_versions_compare_numerically() {
        assert!(version("2026.12.12") > version("2026.09.30"));
        assert!(version("9.10") > version("9.9.1"));
        assert_eq!(
            version("n9.1-essentials_build-www.gyan.dev"),
            version("9.1.0")
        );
        assert_eq!(version("N-12345-gabc"), None);
    }
    #[test]
    #[ignore = "checks the live release feeds"]
    fn live_tool_updates() {
        let r = compare(vec![
            ("ffmpeg", "1.2".into()),
            ("yt-dlp", "2000.01.01".into()),
        ]);
        assert!(
            r.updates && r.lines.iter().all(|s| s.contains("Update available")),
            "{:?}",
            r.lines
        );
    }
    #[test]
    #[ignore = "downloads and verifies real release binaries"]
    fn install_latest_tools() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        install_in(tmp.path(), |s| println!("{s}"))?;
        let bin = active(tmp.path()).context("Tools not activated")?;
        for name in TOOLS {
            verify(name, &bin.join(executable(name)))?;
        }
        Ok(())
    }
}
