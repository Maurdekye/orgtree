use super::*;
use std::path::PathBuf;

const SENT: [&str; 4] = ["uploads", "acme", "@org-inbox", "incoming-7f"];

#[nolog]
fn at(parts: &[&str]) -> PathBuf {
    parts.iter().fold(std::env::temp_dir().join("received-file"), |path, part| path.join(part))
}

#[test]
fn only_a_received_part_is_named_by_its_arrival() {
    let uploads = at(&["uploads"]);
    let part = |file: &str| part_of(&uploads, &at(&SENT).join(file));
    assert_eq!(part("0.part"), Some(("incoming-7f".into(), 0)));
    assert_eq!(part("12.part"), Some(("incoming-7f".into(), 12)));
    for file in ["0.m4a", "part", ".part", "x.part", "-1.part", "+1.part", "99999999999.part"] {
        assert_eq!(part(file), None, "{file}");
    }
    for path in [
        at(&["uploads", "acme", "rhea", "incoming-7f", "0.part"]), // an agent's own upload folder
        at(&["uploads", "acme", "@org-inbox", "0.part"]),
        at(&["uploads", "acme", "@org-inbox", "incoming-7f", "deeper", "0.part"]),
        at(&["scratch", "acme", "@org-inbox", "incoming-7f", "0.part"]), // outside the uploads
    ] {
        assert_eq!(part_of(&uploads, &path), None, "{}", path.display());
    }
}

#[test]
fn a_recorded_name_plays_a_part_and_picks_only_known_formats() {
    let media = |name: &str| super::super::media_file::media_type(Path::new(name));
    assert_eq!(media("voice-note-1797931311126.m4a"), Some("audio/mp4"));
    for name in ["0.part", "page.html", "note.m4a.html", "run.js", "audio/mpeg", "m4a"] {
        assert_eq!(media(name), None, "{name}");
    }
}

#[nolog]
fn described(name: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline; filename=\"0.part\""));
    describe(&mut headers, name);
    headers
}

#[test]
fn a_received_file_has_its_own_name_and_only_a_picture_has_a_type() {
    for (name, mime) in [("a.PNG", "image/png"), ("a.jpeg", "image/jpeg"), ("a.svg", "image/svg+xml"), ("a.pdf", "application/octet-stream"),
        ("a.html", "application/octet-stream"), ("a.js", "application/octet-stream"), ("a", "application/octet-stream")] {
        let headers = described(name);
        assert_eq!(headers[header::CONTENT_TYPE], mime, "{name}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{name}");
        assert!(headers[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with(&format!("inline; filename=\"{name}\"")), "{name}");
        assert_eq!(headers.get(header::CONTENT_SECURITY_POLICY).is_some_and(|v| v.to_str().unwrap().ends_with("; sandbox")), name == "a.svg", "{name}");
    }
}

#[test]
fn a_name_cannot_write_headers_of_its_own() {
    let headers = described("Grüße\r\nX-Evil: 1\".png");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert_eq!(disposition, "inline; filename=\"Gr__e__X-Evil: 1_.png\"; filename*=UTF-8''Gr%C3%BC%C3%9Fe%0D%0AX%2DEvil%3A%201%22%2Epng");
    assert!(headers.get("x-evil").is_none());
}
