use anyhow::{ensure, Result};
use std::{
    io::{BufRead, BufReader, Read, Seek},
    path::Path,
    process::{Command, Stdio},
};

pub fn percentage(line: &str, duration: f64) -> Option<u8> {
    if duration <= 0. || !duration.is_finite() {
        return None;
    }
    let micros = line
        .strip_prefix("out_time_us=")?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(((micros as f64 / 10_000.) / duration).min(99.) as u8)
}

// Keep stderr out of the progress pipe and cap the diagnostics returned to the UI.
pub fn run(
    cmd: &mut Command,
    output: &Path,
    duration: f64,
    mut update: impl FnMut(u8),
) -> Result<()> {
    let mut errors = tempfile::tempfile()?;
    let mut process = cmd
        .args(["-nostats", "-progress", "pipe:1"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(errors.try_clone()?)
        .spawn()?;
    update(0);
    let mut last = 0;
    let stdout = BufReader::new(process.stdout.take().unwrap());
    for line in stdout.lines().map_while(Result::ok) {
        if let Some(p) = percentage(&line, duration) {
            if p > last {
                last = p;
                update(p);
            }
        }
    }
    if !process.wait()?.success() {
        errors.rewind()?;
        let mut message = Vec::new();
        errors.take(16384).read_to_end(&mut message)?;
        anyhow::bail!(
            "FFmpeg failed: {}",
            String::from_utf8_lossy(&message).trim()
        );
    }
    ensure!(output.is_file(), "Missing FFmpeg output");
    update(99);
    Ok(())
}

#[test]
fn timestamps_are_microseconds_and_completion_waits_for_validation() {
    assert_eq!(percentage("out_time_us=1500000", 3.), Some(50));
    assert_eq!(percentage("out_time_us=4000000", 3.), Some(99));
    assert_eq!(percentage("out_time_us=N/A", 3.), None);
    assert_eq!(percentage("out_time_us=0", 0.), None);
}
