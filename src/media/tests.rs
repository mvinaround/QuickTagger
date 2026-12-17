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
