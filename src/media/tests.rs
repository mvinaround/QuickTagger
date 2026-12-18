use super::*;
#[test]
fn round_trip_supported_containers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for fmt in FORMATS {
        let p = dir
            .path()
            .join(format!("Example Artist - Example Title.{fmt}"));
        let mut cmd = command("ffmpeg");
        cmd.args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.3",
        ]);
        if fmt == "mp4" {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "color=size=32x32:duration=0.3",
                "-shortest",
            ]);
        }
        ensure!(
            cmd.args(["-metadata", "comment=remove me"])
                .arg(&p)
                .status()?
                .success(),
            "Fixture generation failed"
        );
        apply(
            &p,
            &Change::Fix(Rules {
                infer: true,
                comments: true,
                ..Default::default()
            }),
        )
        .with_context(|| format!("Repair {fmt}"))?;
        let mut v = read(&p)?;
        assert_eq!(v[0], "Example Title", "{fmt}");
        assert_eq!(v[1], "Example Artist", "{fmt}");
        assert!(lofty::read_from_path(&p)?
            .tags()
            .iter()
            .all(|t| t.get_string(&ItemKey::Comment).is_none()));
        v[2] = "Album".into();
        apply(&p, &Change::Edit(v.clone()))?;
        assert_eq!(read(&p)?, v, "{fmt}");
        apply(&p, &Change::Strip).with_context(|| format!("Strip {fmt}"))?;
        assert_eq!(read(&p)?, Fields::default(), "{fmt}");
        ensure!(
            command("ffmpeg")
                .args(["-loglevel", "error", "-i"])
                .arg(&p)
                .args(["-f", "null", "-"])
                .status()?
                .success(),
            "Decode failed"
        );
    }
    Ok(())
}
#[test]
#[ignore = "requires QUICKTAGGER_TEST_URL pointing to a served MP4 fixture"]
fn download_all_formats() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for fmt in FORMATS {
        let out = dir.path().join(fmt);
        fs::create_dir(&out)?;
        let p = download(&std::env::var("QUICKTAGGER_TEST_URL")?, fmt, &out)?;
        assert_eq!(p.extension().unwrap(), fmt);
        read(&p)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the live iTunes catalogue and FFmpeg"]
fn review_batch_missing_artists() -> Result<()> {
    use crate::{review, Event};
    let dir = tempfile::tempdir()?;
    let mut paths = Vec::new();
    for n in 1..=3 {
        let p = dir.path().join(format!("copy-{n}.mp3"));
        ensure!(
            command("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=duration=0.2",
                    "-metadata",
                    "title=One More Time"
                ])
                .arg(&p)
                .status()?
                .success(),
            "fixture"
        );
        paths.push(p);
    }
    let mut existing = read(&paths[2])?;
    existing[1] = "Existing Artist".into();
    apply(&paths[2], &Change::Edit(existing.clone()))?;
    let (tx, rx) = std::sync::mpsc::channel();
    review::find(paths.clone(), vec![], tx);
    let rows = rx
        .into_iter()
        .find_map(|e| {
            if let Event::Review(rows) = e {
                Some(rows)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(rows.len(), 2);
    for p in &paths[..2] {
        let artists = artists_by_title("One More Time")?;
        let artist = artists
            .into_iter()
            .find(|(name, _)| name == "Daft Punk")
            .context("Daft Punk missing")?
            .0;
        let change = Change::MissingArtist {
            title: "One More Time".into(),
            artist,
        };
        apply(p, &change)?;
        assert_eq!(read(p)?[1], "Daft Punk");
        assert!(apply(p, &change).is_err());
    }
    assert_eq!(read(&paths[2])?, existing);
    Ok(())
}

#[test]
fn rename_preserves_existing_destination() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.MP3");
    ensure!(
        command("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=0.2",
                "-metadata",
                "artist=Band/Name",
                "-metadata",
                "title=Song:Title"
            ])
            .arg(&path)
            .status()?
            .success(),
        "fixture"
    );
    let dest = dir.path().join("Band_Name - Song_Title.MP3");
    fs::write(&dest, b"existing")?;
    assert!(crate::rename::from_tags(&path).is_err());
    assert!(path.exists());
    assert_eq!(fs::read(&dest)?, b"existing");
    fs::remove_file(&dest)?;
    assert_eq!(crate::rename::from_tags(&path)?, dest);
    assert_eq!(crate::rename::from_tags(&dest)?, dest);
    Ok(())
}
