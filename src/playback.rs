use crate::media;
use anyhow::{Context, Result};
use eframe::egui;
use rodio::{OutputStream, Sink, Source};
use std::{
    io::Read,
    path::Path,
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, TryRecvError},
        Arc,
    },
    time::Duration,
};

const RATE: u32 = 48000;
const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const FPS: f64 = 24.0;

// Keep the audio callback independent of disk and decoder stalls.
struct Pcm {
    chunks: Receiver<Vec<i16>>,
    current: std::vec::IntoIter<i16>,
    played: Arc<AtomicU64>,
    gap: usize,
}
impl Iterator for Pcm {
    type Item = i16;
    fn next(&mut self) -> Option<i16> {
        if self.gap > 0 {
            self.gap -= 1;
            return Some(0);
        }
        if self.current.len() == 0 {
            match self.chunks.try_recv() {
                Ok(samples) => self.current = samples.into_iter(),
                Err(TryRecvError::Empty) => {
                    self.gap = 479;
                    return Some(0);
                }
                Err(TryRecvError::Disconnected) => return None,
            }
        }
        let sample = self.current.next()?;
        self.played.fetch_add(1, Ordering::Relaxed);
        Some(sample)
    }
}
impl Source for Pcm {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn decoder(path: &Path, start: f64, args: &[&str]) -> Result<(Process, std::process::ChildStdout)> {
    let mut child = media::command("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-ss",
            &format!("{start:.6}"),
            "-i",
        ])
        .arg(path)
        .args(args)
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Unable to start FFmpeg")?;
    let output = child.stdout.take().context("Missing decoder output")?;
    Ok((Process(child), output))
}
pub struct Playback {
    pub sink: Sink,
    _stream: OutputStream,
    audio: Process,
    played: Arc<AtomicU64>,
    start: f64,
    video: Option<Video>,
}
struct Video {
    _child: Process,
    frames: Receiver<Vec<u8>>,
    next: u64,
}
impl Video {
    fn new(path: &Path, start: f64) -> Result<Self> {
        let (child,mut out)=decoder(path,start,&["-map","0:V:0","-an","-vf","fps=24,scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2","-pix_fmt","rgb24","-f","rawvideo"])?;
        let (tx, frames) = sync_channel(3);
        std::thread::spawn(move || loop {
            let mut frame = vec![0; WIDTH * HEIGHT * 3];
            if out.read_exact(&mut frame).is_err() || tx.send(frame).is_err() {
                break;
            }
        });
        Ok(Self {
            _child: child,
            frames,
            next: 0,
        })
    }
}
impl Playback {
    pub fn start(path: &Path, start: f64, volume: f32, video: bool) -> Result<Self> {
        let (stream, handle) =
            OutputStream::try_default().context("No audio output device available")?;
        let sink = Sink::try_new(&handle)?;
        sink.set_volume(volume);
        let (audio, mut out) = decoder(
            path,
            start,
            &[
                "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-f", "s16le",
            ],
        )?;
        let (tx, chunks) = sync_channel(14);
        std::thread::spawn(move || {
            let mut buf = [0u8; 3840];
            loop {
                let mut used = 0;
                while used < buf.len() {
                    match out.read(&mut buf[used..]) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => used += n,
                    }
                }
                let frames = used / 4 * 4;
                if frames == 0 {
                    break;
                }
                let samples = buf[..frames]
                    .chunks_exact(2)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                if tx.send(samples).is_err() || used < buf.len() {
                    break;
                }
            }
        });
        let played = Arc::new(AtomicU64::new(0));
        let video = if video {
            Some(Video::new(path, start)?)
        } else {
            None
        };
        sink.append(Pcm {
            chunks,
            current: Vec::new().into_iter(),
            played: played.clone(),
            gap: 0,
        });
        Ok(Self {
            sink,
            _stream: stream,
            audio,
            played,
            start,
            video,
        })
    }
    pub fn position(&self) -> f64 {
        self.start + self.played.load(Ordering::Relaxed) as f64 / (2. * RATE as f64)
    }
    pub fn failed(&mut self) -> bool {
        self.audio
            .0
            .try_wait()
            .ok()
            .flatten()
            .is_some_and(|s| !s.success())
            || self.played.load(Ordering::Relaxed) == 0
    }
    pub fn frame(&mut self) -> Option<egui::ColorImage> {
        let now = ((self.position() - self.start) * FPS) as u64;
        let video = self.video.as_mut()?;
        let mut latest = None;
        while video.next <= now {
            let Ok(frame) = video.frames.try_recv() else {
                break;
            };
            latest = Some(frame);
            video.next += 1;
        }
        latest.map(|frame| egui::ColorImage::from_rgb([WIDTH, HEIGHT], &frame))
    }
}
