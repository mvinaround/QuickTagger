use anyhow::{bail, ensure, Context, Result};
use lofty::{
    config::WriteOptions,
    file::TaggedFileExt,
    picture::{Picture, PictureType},
    prelude::*,
    tag::{ItemKey, Tag, TagType},
};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Cursor, Read},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub const FORMATS: [&str; 4] = ["mp3", "flac", "wav", "mp4"];
pub const LABELS: [&str; 5] = ["Title", "Artist", "Album", "Genre", "Track"];
fn keys() -> [ItemKey; 5] {
    [
        ItemKey::TrackTitle,
        ItemKey::TrackArtist,
        ItemKey::AlbumTitle,
        ItemKey::Genre,
        ItemKey::TrackNumber,
    ]
}
pub type Fields = [String; 5];
pub fn read(path: &Path) -> Result<Fields> {
    Ok(inspect(path)?.0)
}
pub fn inspect(path: &Path) -> Result<(Fields, Duration)> {
    let mut values = Fields::default();
    let file = lofty::read_from_path(path)?;
    for (i, key) in keys().iter().enumerate() {
        values[i] = file
            .primary_tag()
            .and_then(|t| t.get_string(key))
            .or_else(|| file.tags().iter().find_map(|t| t.get_string(key)))
            .unwrap_or_default()
            .to_owned();
    }
    Ok((values, file.properties().duration()))
}
#[derive(Clone, Default)]
pub struct Rules {
    pub clean_download: bool,
    pub rename: bool,
    pub spaces: bool,
    pub infer: bool,
    pub comments: bool,
    pub artwork: bool,
    pub lookup: bool,
}
pub enum Change {
    Download(Fields),
    Artwork,
    Edit(Fields),
    Recheck {
        original: Fields,
        title: String,
        artist: String,
    },
    MissingArtist {
        title: String,
        artist: String,
    },
    Fix(Rules),
    Strip,
}
fn catalogue(request: ureq::Request) -> Result<Value> {
    use std::{sync::Mutex, time::Instant};
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    for attempt in 0..3 {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = *last {
            std::thread::sleep(Duration::from_millis(3200).saturating_sub(at.elapsed()));
        }
        *last = Some(Instant::now());
        drop(last);
        match request.clone().call() {
            Ok(response) => return Ok(response.into_json()?),
            Err(ureq::Error::Status(429, response)) if attempt < 2 => {
                let delay = response
                    .header("Retry-After")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(10);
                if delay > 60 {
                    bail!("Catalogue busy. Retry after {delay} seconds");
                }
                std::thread::sleep(Duration::from_secs(delay));
            }
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}
pub fn artists_by_title(title: &str) -> Result<Vec<(String, String)>> {
    ensure!(!title.is_empty(), "Title is empty");
    let title = crate::filename::query_title(title);
    let response: Value = catalogue(
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build()
            .get("https://itunes.apple.com/search")
            .query("term", title)
            .query("entity", "song")
            .query("attribute", "songTerm")
            .query("limit", "100"),
    )?;
    let mut artists = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for hit in response["results"]
        .as_array()
        .context("Invalid catalogue response")?
    {
        let Some(name) = hit["artistName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if hit["trackName"].as_str().is_some_and(|t| {
            crate::filename::key(crate::filename::query_title(t)) == crate::filename::key(title)
        }) && seen.insert(name.to_lowercase())
        {
            artists.push((
                name.to_owned(),
                hit["collectionName"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ));
        }
    }
    Ok(artists)
}
fn lookup(fields: &Fields, match_track: bool) -> Result<Value> {
    let [title, artist, album, ..] = fields;
    ensure!(
        !artist.is_empty() && (!album.is_empty() || !title.is_empty()),
        "Artwork needs artist and title or album"
    );
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let term = format!(
        "{artist} {}",
        if match_track || album.is_empty() {
            crate::filename::query_title(title)
        } else {
            album
        }
    );
    let json: Value = catalogue(
        agent
            .get("https://itunes.apple.com/search")
            .query("term", &term)
            .query("entity", "song")
            .query("limit", "40"),
    )?;
    let hits = json["results"]
        .as_array()
        .context("Invalid artwork search response")?;
    let eq = |v: &Value, s: &str| {
        v.as_str()
            .is_some_and(|x| crate::filename::key(x) == crate::filename::key(s))
    };
    let hit = hits
        .iter()
        .find(|v| {
            eq(&v["artistName"], artist)
                && (album.is_empty() || eq(&v["collectionName"], album))
                && ((!match_track && !album.is_empty())
                    || v["trackName"].as_str().is_some_and(|t| {
                        crate::filename::key(crate::filename::query_title(t))
                            == crate::filename::key(crate::filename::query_title(title))
                    }))
        })
        .context("No matching catalogue entry found")?;
    Ok(hit.clone())
}
fn cover(hit: &Value) -> Result<Picture> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let link = hit["artworkUrl100"]
        .as_str()
        .context("Cover URL missing")?
        .replace("100x100bb", "600x600bb");
    let mut data = Vec::new();
    agent
        .get(&link)
        .call()?
        .into_reader()
        .take(10_000_001)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= 10_000_000, "Cover is too large");
    let mut pic = Picture::from_reader(&mut Cursor::new(data))?;
    pic.set_pic_type(PictureType::CoverFront);
    Ok(pic)
}
pub fn apply(path: &Path, change: &Change) -> Result<String> {
    std::panic::catch_unwind(|| apply_staged(path, change))
        .map_err(|_| anyhow::anyhow!("Tag writer failed on {}", path.display()))?
}
fn apply_staged(path: &Path, change: &Change) -> Result<String> {
    let original = fs::metadata(path)?;
    ensure!(!original.permissions().readonly(), "File is read-only");
    let mut values = read(path)?;
    let mut file = lofty::read_from_path(path)?;
    let mut notice = String::new();
    let temp = tempfile::Builder::new()
        .suffix(&format!(
            ".{}",
            path.extension().unwrap_or_default().to_string_lossy()
        ))
        .tempfile_in(path.parent().context("Missing folder")?)?;
    fs::copy(path, temp.path())?;
    if matches!(change, Change::Strip) {
        for tag in file.tags() {
            tag.tag_type().remove_from_path(temp.path())?;
        }
    } else {
        let primary = file.primary_tag_type();
        let downloaded =
            crate::filename::video_stem(&path.file_stem().unwrap_or_default().to_string_lossy())
                .is_some();
        let cleanup = matches!(change, Change::Download(_))
            || (downloaded
                && (matches!(change,Change::Fix(r) if r.clean_download)
                    || matches!(change, Change::MissingArtist { .. })));
        let migrate = primary == TagType::Id3v2
            && (cleanup
                || matches!(
                    change,
                    Change::Edit(_) | Change::Recheck { .. } | Change::MissingArtist { .. }
                )
                || matches!(change,Change::Fix(r) if r.comments || r.infer));
        let legacy = file.tag(TagType::Id3v1).filter(|_| migrate).cloned();
        if file.primary_tag().is_none() {
            file.insert_tag(Tag::new(primary));
        }
        let tag = file.primary_tag_mut().context("Unsupported tag format")?;
        if let Some(legacy) = &legacy {
            for item in legacy.items() {
                if tag.get(item.key()).is_none() {
                    tag.insert(item.clone());
                }
            }
        }
        match change {
            Change::Edit(v) | Change::Download(v) => values = v.clone(),
            Change::Recheck {
                original,
                title,
                artist,
            } => {
                ensure!(
                    &values == original,
                    "Track changed since recheck. Run Force recheck again."
                );
                values[0] = title.clone();
                values[1] = artist.clone();
            }
            Change::MissingArtist { title, artist } => {
                let mut inferred = values.clone();
                crate::filename::infer(path, &mut inferred);
                let same_artist_repair = inferred != values && inferred[1] == *artist;
                ensure!(
                    (values[1].trim().is_empty() || same_artist_repair) && inferred[0] == *title,
                    "Track changed since lookup"
                );
                values = inferred;
                values[1] = artist.clone();
            }
            Change::Fix(r) => {
                if r.spaces {
                    for v in &mut values {
                        *v = v.split_whitespace().collect::<Vec<_>>().join(" ");
                    }
                }
                if r.infer || cleanup {
                    crate::filename::infer(path, &mut values);
                }
                if r.lookup {
                    match lookup(&values, true) {
                        Ok(hit) => {
                            for (i, key) in [
                                (2, "collectionName"),
                                (3, "primaryGenreName"),
                                (4, "trackNumber"),
                            ] {
                                if values[i].is_empty() {
                                    values[i] = hit[key]
                                        .as_str()
                                        .map(str::to_owned)
                                        .or_else(|| hit[key].as_u64().map(|n| n.to_string()))
                                        .unwrap_or_default();
                                }
                            }
                        }
                        Err(e) => notice = format!("Lookup skipped: {e}"),
                    }
                }
            }
            Change::Artwork => {
                let pic = cover(&lookup(&values, false)?)?;
                tag.remove_picture_type(PictureType::CoverFront);
                tag.push_picture(pic);
            }
            Change::Strip => unreachable!(),
        }
        for (k, v) in keys().into_iter().zip(values.iter().cloned()) {
            if matches!(change, Change::Recheck { .. })
                && !matches!(k, ItemKey::TrackArtist | ItemKey::TrackTitle)
            {
                continue;
            }
            if matches!(change, Change::Artwork)
                || (matches!(change, Change::MissingArtist { .. })
                    && !matches!(
                        k,
                        ItemKey::TrackArtist | ItemKey::TrackTitle | ItemKey::TrackNumber
                    ))
            {
                continue;
            }
            if v.is_empty() {
                tag.remove_key(&k);
            } else {
                tag.insert_text(k, v);
            }
        }
        for t in file.tags() {
            let mut t = t.clone();
            // Older yt-dlp files have a second, byte-limited ID3v1 copy.
            // Retire it after migrating any unique fields to ID3v2.
            if t.tag_type() == TagType::Id3v1 && migrate {
                t.tag_type().remove_from_path(temp.path())?;
                continue;
            }
            let secondary_edit = t.tag_type() != primary && matches!(change, Change::Edit(_));
            if secondary_edit {
                for (k, v) in keys().into_iter().zip(&values) {
                    if t.get(&k).is_some() {
                        t.remove_key(&k);
                        if !v.is_empty() {
                            t.insert_text(k, v.clone());
                        }
                    }
                }
            }
            if cleanup {
                for key in [
                    ItemKey::Description,
                    ItemKey::PodcastDescription,
                    ItemKey::PodcastUrl,
                    ItemKey::EncoderSoftware,
                    ItemKey::EncoderSettings,
                    ItemKey::RecordingDate,
                ] {
                    t.remove_key(&key);
                }
                t.retain(|item| match item.key() {
                    ItemKey::Unknown(s) => !matches!(
                        s.to_lowercase().as_str(),
                        "description" | "synopsis" | "purl"
                    ),
                    _ => true,
                });
                if t.tag_type() == TagType::Id3v2 {
                    let mut id3 = lofty::id3::v2::Id3v2Tag::from(t);
                    for key in ["description", "synopsis", "purl"] {
                        id3.remove_user_text(key);
                    }
                    t = id3.into();
                }
            }
            if cleanup || matches!(change,Change::Fix(r) if r.comments) {
                t.remove_key(&ItemKey::Comment);
            }
            if cleanup
                || secondary_edit
                || t.tag_type() == primary
                || matches!(change,Change::Fix(r) if r.comments)
            {
                t.save_to_path(temp.path(), WriteOptions::default())?;
            }
        }
    }
    lofty::read_from_path(temp.path()).context("Edited file failed validation")?;
    ensure!(
        fs::metadata(path)?.modified()? == original.modified()?,
        "File changed while editing"
    );
    temp.persist(path)?;
    Ok(notice)
}
pub fn command(name: &str) -> Command {
    crate::setup::raw_command(&crate::setup::resolve(name))
}
#[cfg(test)]
pub fn download(url: &str, fmt: &str, dir: &Path) -> Result<PathBuf> {
    download_item(url, fmt, dir, None, false, |_| {}, |_, _| {})
}
pub fn download_item(
    url: &str,
    fmt: &str,
    dir: &Path,
    index: Option<usize>,
    vegas: bool,
    mut progress: impl FnMut(u8),
    stage_changed: impl FnMut(&'static str, u8),
) -> Result<PathBuf> {
    let parsed = url::Url::parse(url)?;
    ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "Enter an HTTP or HTTPS URL"
    );
    ensure!(FORMATS.contains(&fmt), "Unsupported format");
    let stage = tempfile::tempdir_in(dir)?;
    let mut cmd = command("yt-dlp");
    if let Some(bin) = crate::setup::managed().filter(|p| {
        p.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX))
            .is_file()
    }) {
        cmd.arg("--ffmpeg-location").arg(bin);
    }
    if let Some(n) = index {
        cmd.args(["--yes-playlist", "--playlist-items", &n.to_string()]);
    } else {
        cmd.arg("--no-playlist");
    }
    cmd.args([
        "--ignore-config",
        "--no-simulate",
        "--progress",
        "--newline",
        "--no-colors",
        "--progress-delta",
        "0.25",
        "--progress-template",
        "download:QT:%(progress._percent_str)s",
        "--no-overwrites",
        "--windows-filenames",
        "--encoding",
        "utf-8",
        "--print",
        "after_move:%(.{filepath,title,track,artist,album,genre,track_number})j",
        "--no-embed-metadata",
        "-P",
    ])
    .arg(stage.path())
    .args(["-o", "%(title).140B [%(id)s].%(ext)s"]);
    if fmt == "mp4" {
        cmd.args([
            "-f",
            "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b",
            "--merge-output-format",
            "mp4",
            "--recode-video",
            "mp4",
        ]);
    } else {
        cmd.args([
            "-f",
            "ba/b",
            "-x",
            "--audio-format",
            fmt,
            "--audio-quality",
            "0",
        ]);
    }
    use std::process::Stdio;
    let errors = tempfile::tempfile()?;
    let mut child = cmd
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(errors.try_clone()?)
        .spawn()
        .context("Could not launch yt-dlp")?;
    let mut info = None;
    progress(0);
    let output = BufReader::new(child.stdout.take().unwrap());
    let mut last = 0;
    for line in output.lines().map_while(Result::ok) {
        if let Some(percent) = line.strip_prefix("QT:") {
            if let Ok(p) = percent.trim().trim_end_matches('%').parse::<f32>() {
                let p = (p as u8).min(99);
                if p != last {
                    progress(p);
                    last = p;
                }
            }
        } else if line.starts_with('{') {
            info = Some(serde_json::from_str::<Value>(&line));
        }
    }
    if !child.wait()?.success() {
        use std::io::Seek;
        let mut errors = errors;
        errors.rewind()?;
        let mut text = String::new();
        errors.take(16384).read_to_string(&mut text)?;
        bail!("yt-dlp: {}", text.trim());
    }
    let info = info.context("No download path returned")??;
    let p = PathBuf::from(
        info["filepath"]
            .as_str()
            .context("Missing downloaded path")?,
    );
    ensure!(p.is_file(), "Downloaded file missing: {}", p.display());
    ensure!(
        p.canonicalize()?.parent() == Some(stage.path().canonicalize()?.as_path()),
        "Unexpected download location"
    );
    let mut fields = read(&p)?;
    for (i, key) in [(1, "artist"), (2, "album"), (3, "genre")] {
        if let Some(value) = info[key].as_str().filter(|s| !s.trim().is_empty()) {
            fields[i] = value.trim().to_owned();
        }
    }
    if let Some(track) = info["track_number"].as_u64() {
        fields[4] = track.to_string();
    }
    let title = info["track"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| info["title"].as_str())
        .context("Missing media title")?;
    crate::filename::repair_video(title, &mut fields);
    let dest = dir.join(crate::rename::filename(&fields, fmt, true)?);
    apply(&p, &Change::Download(fields))?;
    if fmt == "mp4" && vegas {
        crate::vegas::export(&p, &dest, stage_changed)?;
    } else {
        crate::rename::move_exclusive(&p, &dest).with_context(|| {
            format!(
                "Cannot save {}. Check for an existing file.",
                dest.display()
            )
        })?;
    }
    progress(100);
    Ok(dest)
}

#[cfg(test)]
mod tests;
