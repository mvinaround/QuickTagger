use crate::media::Fields;
use std::path::Path;

fn promotion(note: &str) -> bool {
    let n = note.trim().to_lowercase();
    matches!(
        n.as_str(),
        "hd" | "4k"
            | "4k hd"
            | "visualizer"
            | "video"
            | "lyrics"
            | "official audio"
            | "official visualizer"
    ) || ((n.contains("official") || n.contains("lyric"))
        && (n.contains("video") || n.contains("audio")))
}
fn cleaned(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find(['(', '[']) {
        out.push_str(&rest[..at]);
        let close = if rest.as_bytes()[at] == b'(' {
            ')'
        } else {
            ']'
        };
        let Some(end) = rest[at + 1..].find(close).map(|n| n + at + 1) else {
            out.push_str(&rest[at..]);
            rest = "";
            break;
        };
        if !promotion(&rest[at + 1..end]) {
            out.push_str(&rest[at..=end]);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out.replace('？', "?")
        .replace('＂', "\"")
        .replace('⧸', "/")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn video_stem(stem: &str) -> Option<&str> {
    let (base, id) = stem.strip_suffix(']')?.rsplit_once(" [")?;
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(base)
}
fn split_credit(body: &str) -> (&str, &str) {
    // A hyphen inside a version or album qualifier belongs to the title.
    if let Some((artist, title)) = body.split_once(" - ") {
        if !artist.contains(['(', '[']) && !artist.trim().is_empty() && !title.trim().is_empty() {
            return (artist.trim(), title.trim());
        }
    }
    if let Some(end) = body.rfind(") ") {
        let left = &body[..=end];
        let credit = body[end + 2..].trim();
        if !credit.is_empty()
            && !credit.starts_with(['(', '['])
            && left
                .rsplit_once('(')
                .is_some_and(|(_, q)| q.to_lowercase().contains("mix"))
        {
            return (credit, left);
        }
    }
    ("", body)
}
pub fn repair_video(title: &str, fields: &mut Fields) {
    let (artist, raw) = split_credit(title);
    if !artist.is_empty() {
        fields[1] = artist.to_owned();
    }
    fields[0] = cleaned(raw);
    if matches!(
        fields[3].trim().to_ascii_lowercase().as_str(),
        "music"
            | "people & blogs"
            | "entertainment"
            | "film & animation"
            | "news & politics"
            | "nonprofits & activism"
            | "howto & style"
            | "science & technology"
            | "travel & events"
            | "pets & animals"
            | "autos & vehicles"
    ) {
        fields[3].clear();
    }
}
pub fn infer(path: &Path, fields: &mut Fields) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some(base) = video_stem(&stem) {
        let title = if fields[0].trim().is_empty() || fields[0] == stem || fields[0] == base {
            let mut text = base.replace('_', " ");
            for suffix in [
                " HD",
                " 4K",
                " Official Animated Music Video",
                " Official Animated Video",
                " Official 4K Music Video",
                " Official 4K Video",
                " Official Music Video",
                " Official Lyric Video",
                " Official Video",
                " Lyric Video",
                " Official Audio",
                " Visualizer",
            ] {
                if let Some(short) = text.strip_suffix(suffix) {
                    text = short.to_owned();
                }
            }
            text
        } else {
            fields[0].clone()
        };
        repair_video(&title, fields);
        return;
    }
    let (prefix, body) = stem
        .split_once(" - ")
        .filter(|(s, _)| !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or(("", &stem));
    let (artist, raw) = split_credit(body);
    let old_parser_title = stem.split_once(" - ").map(|(_, t)| t).unwrap_or(&stem);
    let legacy = !prefix.is_empty() && fields[1] == prefix && fields[0] == old_parser_title;
    if fields[1].trim().is_empty() || legacy {
        fields[1] = artist.trim().to_owned();
    }
    if fields[0].trim().is_empty()
        || legacy
        || fields[0] == stem
        || fields[0] == body
        || fields[0] == raw
    {
        fields[0] = cleaned(raw);
    }
    if fields[4].is_empty() && !prefix.is_empty() {
        fields[4] = prefix.parse::<u32>().unwrap_or_default().to_string();
    }
}
pub fn query_title(title: &str) -> &str {
    let mut result = title.trim();
    while result.ends_with(')') {
        let Some((base, note)) = result.rsplit_once('(') else {
            break;
        };
        let n = note.to_lowercase();
        if [
            "remaster",
            "version",
            "edition",
            "soundtrack",
            "ultimate mix",
            "anniversary",
        ]
        .iter()
        .any(|k| n.contains(k))
        {
            result = base.trim_end_matches([' ', '.']);
        } else {
            break;
        }
    }
    result
}
pub fn key(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downloader_fields_use_the_credited_artist() {
        let mut fields = Fields::default();
        fields[0] = "Idina Menzel & Michael Bublé - Baby It's Cold Outside (Official Video)".into();
        fields[1] = "Idina Menzel".into();
        fields[3] = "People & Blogs".into();
        infer(
            Path::new("Idina_Menzel_Michael_Buble_-_Baby_It_s_Cold_Outside [6bbuBubZ1yE].mp3"),
            &mut fields,
        );
        assert_eq!(fields[0], "Baby It's Cold Outside");
        assert_eq!(fields[1], "Idina Menzel & Michael Bublé");
        assert!(fields[3].is_empty());
        let mut fallback = Fields::default();
        infer(
            Path::new("Example_Band_-_Winter_Song_Official_Video_HD [00000000000].mp3"),
            &mut fallback,
        );
        assert_eq!(fallback[0], "Winter Song");
        assert_eq!(fallback[1], "Example Band");
    }
    #[test]
    fn numbered_compilation() {
        let mut v = Fields::default();
        infer(
            Path::new("02 - Wham! - Last Christmas (Official Video) [4K].mp3"),
            &mut v,
        );
        assert_eq!(
            (&v[0], &v[1], &v[4]),
            (&"Last Christmas".into(), &"Wham!".into(), &"2".into())
        );
        let mut v = Fields::default();
        infer(
            Path::new("59 - Christmas Wrapping (Long Version).mp3"),
            &mut v,
        );
        assert_eq!(v[0], "Christmas Wrapping (Long Version)");
        assert!(v[1].is_empty());
        assert_eq!(query_title(&v[0]), "Christmas Wrapping");
    }
}
