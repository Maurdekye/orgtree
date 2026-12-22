//! A picture received through a mail hub is `@org-inbox/<id>/<n>.part` on disk. It reaches the agent as a picture in
//! every program, exactly like one uploaded under its own name; a file that only claims to be one stays a file.
use super::*;
use std::path::PathBuf;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-synthetic-";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0-synthetic-";
const GIF: &[u8] = b"GIF89a-synthetic-";
const WEBP: &[u8] = b"RIFF\x10\x00\x00\x00WEBP-synthetic-";

struct Received(PathBuf);
#[nolog]
impl Received {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::util::uid("received-picture"));
        std::fs::create_dir_all(root.join("uploads/acme/@org-inbox/incoming-1")).unwrap();
        Self(root)
    }
    fn part(&self, n: usize, name: &str, bytes: &[u8]) -> Value {
        self.file(&format!("uploads/acme/@org-inbox/incoming-1/{n}.part"), name, bytes)
    }
    fn file(&self, at: &str, name: &str, bytes: &[u8]) -> Value {
        let path = self.0.join(at);
        std::fs::write(&path, bytes).unwrap();
        json!({ "name": name, "path": path.to_string_lossy(), "bytes": bytes.len() })
    }
}
#[nolog]
impl Drop for Received {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[nolog]
fn mail(attachments: Vec<Value>) -> Vec<Mail> {
    vec![mail_of(&json!({ "uid": "m1", "sender": "@net:kim.rig", "kind": "message", "body": "look", "notice": false,
        "created_at": "2026-12-22T09:02:00Z", "attachments": attachments }))]
}

/// What each program is given: the media type (Codex is given the path and reads the type itself).
#[nolog]
fn shown(mails: &[Mail]) -> [Vec<String>; 4] {
    let types = |parts: Vec<Value>, at: &str| parts.iter().map(|p| p.pointer(at).unwrap().as_str().unwrap().to_string()).collect::<Vec<_>>();
    [
        types(images_for(mails), "/source/media_type"),
        types(codex_images(mails), "/path"),
        types(agy_acp::acp_images_for(mails), "/mimeType"),
        types(musert::images(&attached_pictures(mails)), "/mediaType"),
    ]
}

#[test]
fn a_received_picture_is_shown_by_every_program() {
    let r = Received::new();
    let files = vec![r.part(0, "photo.PNG", PNG), r.part(1, "photo.jpeg", JPEG), r.part(2, "moving.gif", GIF), r.part(3, "small.webp", WEBP)];
    let paths: Vec<String> = files.iter().map(|f| f["path"].as_str().unwrap().to_string()).collect();
    let types = ["image/png", "image/jpeg", "image/gif", "image/webp"].map(str::to_string).to_vec();
    assert_eq!(shown(&mail(files)), [types.clone(), paths, types.clone(), types]);
}

#[test]
fn the_picture_is_what_its_content_is() {
    let r = Received::new();
    let [claude, codex, agy, muse] = shown(&mail(vec![r.part(0, "photo.png", JPEG)]));
    assert_eq!((claude, codex.len(), agy, muse), (vec!["image/jpeg".into()], 1, vec!["image/jpeg".into()], vec!["image/jpeg".into()]));
}

#[test]
fn a_file_that_only_claims_to_be_a_picture_stays_a_file() {
    let r = Received::new();
    let files = vec![
        r.part(0, "photo.png", b"<html>"), r.part(1, "empty.png", b""), r.part(2, "voice.m4a", PNG), r.part(3, "drawing.svg", b"<svg/>"),
        r.file("uploads/acme/0.part", "elsewhere.png", PNG), // not a received file
        json!({ "name": "gone.png", "path": r.0.join("uploads/acme/@org-inbox/incoming-1/9.part").to_string_lossy() }),
        json!({ "name": "no-path.png" }),
    ];
    assert_eq!(shown(&mail(files)), [vec![], vec![], vec![], vec![]] as [Vec<String>; 4]);
}

#[test]
fn a_large_received_picture_keeps_the_size_limit() {
    let r = Received::new();
    let mut big = PNG.to_vec();
    big.resize(5 * 1024 * 1024, 0);
    let mails = mail(vec![r.part(0, "big.png", &big)]);
    let [claude, _, agy, muse] = shown(&mails);
    assert_eq!((claude.len(), agy.len(), muse.len()), (0, 0, 0));
    let text = crate::runtime::envelope::mail_block(&[&mails[0]], &HashMap::new(), true);
    assert!(text.contains("NOT loaded into your context: it is unreadable or larger than 5 MB") && text.contains("copy it to one ending in .png first"), "{text}");
}

#[test]
fn the_attachment_line_says_what_a_received_file_was_sent_as() {
    let r = Received::new();
    let mails = mail(vec![r.part(0, "photo.png", PNG), r.part(1, "voice] [note\n.m4a", b"sound"), r.file("plain.png", "plain.png", PNG)]);
    let block = |start| crate::runtime::envelope::mail_block(&[&mails[0]], &HashMap::new(), start);
    let start = block(true);
    assert!(start.contains("0.part (19 B, sent as photo.png) — read it from there]"), "{start}");
    assert!(start.contains("1.part (5 B, sent as voice   note .m4a) — read it from there]"), "{start}");
    assert!(start.contains("plain.png (19 B) — read it from there]"), "an ordinary file's line is unchanged: {start}");
    assert!(!start.contains("an IMAGE"), "it is in the turn: {start}");
    let mid = block(false);
    assert_eq!(mid.matches("↳ an IMAGE. This mid-turn delivery is text-only").count(), 2, "{mid}");
    assert_eq!(mid.matches("copy it to one ending in .png first").count(), 1, "only the received one: {mid}");
}
