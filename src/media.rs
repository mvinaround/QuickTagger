use anyhow::{bail, ensure, Context, Result};
use lofty::{
    config::WriteOptions,
    file::TaggedFileExt,
    picture::{Picture, PictureType},
    prelude::*,
    tag::{ItemKey, Tag},
};
use serde_json::Value;
use std::{
    fs,
    io::{Cursor, Read},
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
    Ok(values)
}
#[derive(Clone, Default)]
pub struct Rules {
    pub spaces: bool,
    pub infer: bool,
    pub comments: bool,
    pub artwork: bool,
    pub lookup: bool,
}
pub enum Change {
    Edit(Fields),
    MissingArtist { title: String, artist: String },
    Fix(Rules),
    Strip,
}
pub fn search_title(path: &Path, fields: &Fields) -> String {
    if !fields[0].trim().is_empty() {
        return fields[0].trim().to_owned();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.split_once(" - ")
        .map(|(_, title)| title)
        .unwrap_or(&stem)
        .trim()
        .to_owned()
}
pub fn artists_by_title(title: &str) -> Result<Vec<(String, String)>> {
    ensure!(!title.is_empty(), "Title is empty");
    let response: Value = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build()
        .get("https://itunes.apple.com/search")
        .query("term", title)
        .query("entity", "song")
        .query("attribute", "songTerm")
        .query("limit", "100")
        .call()?
        .into_json()?;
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
        if hit["trackName"]
            .as_str()
            .is_some_and(|t| t.trim().to_lowercase() == title.trim().to_lowercase())
            && seen.insert(name.to_lowercase())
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
            title
        } else {
            album
        }
    );
    let json: Value = agent
        .get("https://itunes.apple.com/search")
        .query("term", &term)
        .query("entity", "song")
        .query("limit", "40")
        .call()?
        .into_json()?;
    let hits = json["results"]
        .as_array()
        .context("Invalid artwork search response")?;
    let eq = |v: &Value, s: &str| {
        v.as_str()
            .is_some_and(|x| x.trim().to_lowercase() == s.trim().to_lowercase())
    };
    let hit = hits
        .iter()
        .find(|v| {
            eq(&v["artistName"], artist)
                && (album.is_empty() || eq(&v["collectionName"], album))
                && ((!match_track && !album.is_empty()) || eq(&v["trackName"], title))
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
        if file.primary_tag().is_none() {
            file.insert_tag(Tag::new(primary));
        }
        let tag = file.primary_tag_mut().context("Unsupported tag format")?;
        match change {
            Change::Edit(v) => values = v.clone(),
            Change::MissingArtist { title, artist } => {
                ensure!(
                    values[1].trim().is_empty() && search_title(path, &values) == *title,
                    "Track changed since lookup"
                );
                values[1] = artist.clone();
            }
            Change::Fix(r) => {
                if r.spaces {
                    for v in &mut values {
                        *v = v.split_whitespace().collect::<Vec<_>>().join(" ");
                    }
                }
                if r.infer {
                    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                    let (artist, title) = stem.split_once(" - ").unwrap_or(("", &stem));
                    if values[0].is_empty() {
                        values[0] = title.trim().to_owned();
                    }
                    if values[1].is_empty() {
                        values[1] = artist.trim().to_owned();
                    }
                }
                if r.artwork || r.lookup {
                    match lookup(&values, r.lookup) {
                        Ok(hit) => {
                            if r.lookup {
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
                            if r.artwork {
                                match cover(&hit) {
                                    Ok(pic) => {
                                        tag.remove_picture_type(PictureType::CoverFront);
                                        tag.push_picture(pic);
                                    }
                                    Err(e) => notice = format!("Artwork skipped: {e}"),
                                }
                            }
                        }
                        Err(e) => notice = format!("Lookup skipped: {e}"),
                    }
                }
            }
            Change::Strip => unreachable!(),
        }
        for (k, v) in keys().into_iter().zip(values.iter().cloned()) {
            if matches!(change, Change::MissingArtist { .. }) && k != ItemKey::TrackArtist {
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
            if matches!(change,Change::Fix(r) if r.comments) {
                t.remove_key(&ItemKey::Comment);
            }
            if secondary_edit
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
pub fn download(url: &str, fmt: &str, dir: &Path) -> Result<PathBuf> {
    let parsed = url::Url::parse(url)?;
    ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "Enter an HTTP or HTTPS URL"
    );
    ensure!(FORMATS.contains(&fmt), "Unsupported format");
    let mut cmd = command("yt-dlp");
    if let Some(bin) = crate::setup::managed().filter(|p| {
        p.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX))
            .is_file()
    }) {
        cmd.arg("--ffmpeg-location").arg(bin);
    }
    cmd.args([
        "--ignore-config",
        "--no-playlist",
        "--no-overwrites",
        "--windows-filenames",
        "--restrict-filenames",
        "--print",
        "after_move:filepath",
        "--embed-metadata",
        "-P",
    ])
    .arg(dir)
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
    let out = cmd
        .arg("--")
        .arg(url)
        .output()
        .context("Could not launch yt-dlp. Install it and add it to PATH")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let p = PathBuf::from(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .last()
            .context("No download path returned")?,
    );
    ensure!(p.is_file(), "Downloaded file missing: {}", p.display());
    Ok(p)
}

#[cfg(test)]
mod tests;
