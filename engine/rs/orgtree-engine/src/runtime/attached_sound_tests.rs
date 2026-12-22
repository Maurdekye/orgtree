//! A recording reaches an agent as sound only where its model hears, the file is what its name says and it fits;
//! everywhere else the agent gets the file and one line about it.
use super::*;
use std::path::PathBuf;

struct Files(PathBuf);
#[nolog]
impl Files {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::util::uid("attached-sound"));
        std::fs::create_dir_all(root.join("uploads/acme/@org-inbox/incoming-1")).unwrap();
        Self(root)
    }
    fn file(&self, at: &str, name: &str, bytes: &[u8]) -> Value {
        let path = self.0.join(at);
        std::fs::write(&path, bytes).unwrap();
        json!({ "name": name, "path": path.to_string_lossy(), "bytes": bytes.len() })
    }
    fn received(&self, n: usize, name: &str, bytes: &[u8]) -> Value {
        self.file(&format!("uploads/acme/@org-inbox/incoming-1/{n}.part"), name, bytes)
    }
}
#[nolog]
impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const HEARS: Senses = Senses { pictures_mid_turn: true, sound: true };

/// An M4A of so many seconds, padded to `size`.
#[nolog]
fn m4a(seconds: u32, size: usize) -> Vec<u8> {
    let mut b = b"\0\0\0\x1cftypM4A \0\0\0\0\0\0\0\x6cmvhd\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
    b.extend(1000u32.to_be_bytes());
    b.extend((seconds * 1000).to_be_bytes());
    b.resize(size.max(b.len()), 0);
    b
}

#[nolog]
fn wav(seconds: usize) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    b.extend(8000u32.to_le_bytes());
    b.extend(1000u32.to_le_bytes()); // bytes a second
    b.resize(seconds * 1000, 0);
    b
}

#[nolog]
fn ogg(seconds: u64) -> Vec<u8> {
    let mut b = b"OggS\0\x02\0\0\0\0\0\0\0\0....OpusHead....OggS\0\x04".to_vec();
    b.extend((seconds * 48_000).to_le_bytes());
    b
}

#[nolog]
fn given(files: Vec<Value>, senses: Senses, mid_turn: bool) -> Vec<Value> {
    let mut rows = vec![json!({ "attachments": files })];
    give(&mut rows, senses, mid_turn);
    rows[0]["attachments"].as_array().unwrap().iter().map(|a| a["given"].clone()).collect()
}

#[test]
fn a_model_that_hears_gets_recordings_as_sound() {
    let f = Files::new();
    let files = || vec![f.received(0, "voice-note.m4a", &m4a(5, 0)), f.received(1, "Song.MP3", b"ID3..."), f.file("a.mp3", "a.mp3", b"\xff\xfb\x90"),
        f.file("b.wav", "b.wav", &wav(3)), f.file("c.ogg", "c.ogg", &ogg(3))];
    for mid_turn in [false, true] { assert_eq!(given(files(), HEARS, mid_turn), vec![json!("sound"); 5]); }
    assert_eq!(given(files(), Senses { sound: false, ..HEARS }, true), vec![Value::Null; 5], "a model that can't hear");
}

#[test]
fn a_recording_that_cannot_be_given_stays_a_file() {
    let f = Files::new();
    let files = vec![
        f.received(0, "long.m4a", &m4a(601, 0)), f.received(1, "big.m4a", &m4a(5, RECORDING_MAX as usize + 1)), f.received(2, "fake.m4a", b"<html>"),
        f.received(3, "a.flac", b"fLaC"), f.received(4, "a.aac", b"\xff\xf1"), f.file("long.wav", "long.wav", &wav(601)), f.file("long.ogg", "long.ogg", &ogg(601)),
        json!({ "name": "gone.mp3", "path": f.0.join("gone.mp3").to_string_lossy() }),
        f.file("clip.webm", "clip.webm", b"..."), f.file("notes.txt", "notes.txt", b"..."),
    ];
    let mut want = vec![json!("file"); 8];
    want.extend([Value::Null, Value::Null]);
    assert_eq!(given(files, HEARS, false), want);
    assert_eq!(given(vec![f.file("edge.m4a", "edge.m4a", &m4a(600, RECORDING_MAX as usize))], HEARS, false), ["sound"], "exactly at both limits");
}

#[test]
fn one_delivery_has_a_limit_of_its_own() {
    let f = Files::new();
    let four = || m4a(5, 4 * 1024 * 1024);
    let mut rows: Vec<Value> = (0..3).map(|n| json!({ "attachments": [f.file(&format!("{n}.m4a"), "n.m4a", &four())] })).collect();
    rows.push(json!({ "attachments": [f.file("small.m4a", "small.m4a", &m4a(5, 0))] }));
    give(&mut rows, HEARS, false);
    assert_eq!(rows.iter().map(|r| r["attachments"][0]["given"].as_str().unwrap()).collect::<Vec<_>>(), ["sound", "sound", "file", "sound"], "a small one still fits");
}

#[test]
fn a_refused_recording_is_not_given_again() {
    let f = Files::new();
    let mut rows = vec![json!({ "extra": { "no_sound": 7 }, "attachments": [f.received(0, "voice.m4a", &m4a(5, 0))] })];
    give(&mut rows, HEARS, false);
    assert!(rows[0]["attachments"][0]["given"].is_null() && codex_items(&rows[0]["attachments"]).is_empty());
}

#[test]
fn pictures_join_a_running_turn_where_the_program_takes_them() {
    let f = Files::new();
    let files = || vec![f.received(0, "photo.png", b"\x89PNG\r\n\x1a\n-synthetic-"), f.received(1, "fake.png", b"<html>")];
    assert_eq!(given(files(), HEARS, true), [json!("picture"), Value::Null]);
    assert_eq!(given(files(), HEARS, false), [Value::Null, Value::Null], "a turn's start shows them already");
    assert_eq!(given(files(), Senses::default(), true), [Value::Null, Value::Null]);
}

#[test]
fn codex_is_given_the_bytes_with_their_type() {
    let f = Files::new();
    let mut rows = vec![json!({ "attachments": [f.received(0, "voice.m4a", &m4a(5, 0)), f.received(1, "fake.m4a", b"<html>"), f.received(2, "a.mp3", b"ID3...")] })];
    assert!(codex_items(&rows[0]["attachments"]).is_empty(), "nothing unmarked");
    give(&mut rows, HEARS, false);
    let items = codex_items(&rows[0]["attachments"]);
    assert_eq!(items.len(), 2);
    assert_eq!(items[1], json!({ "type": "audio", "url": "data:audio/mpeg;base64,SUQzLi4u" }));
    assert!(items[0]["url"].as_str().unwrap().starts_with("data:audio/mp4;base64,"));
    let blocks = acp_blocks(&rows[0]["attachments"]);
    assert_eq!((blocks.len(), &blocks[1]), (2, &json!({ "type": "audio", "mimeType": "audio/mpeg", "data": "SUQzLi4u" })), "Antigravity");
}

#[test]
fn the_line_says_whether_it_can_be_heard() {
    let mut n = 0;
    let mut said = |name: &str, given: &str| line(&json!({ "name": name, "path": format!("C:/x/{name}"), "given": given }), &mut n);
    assert!(said("a.m4a", "sound").unwrap().contains("(number 1): listen to it"));
    assert!(said("b.mp3", "sound").unwrap().contains("(number 2)"));
    let kept = said("c.m4a", "file").unwrap();
    assert!(kept.contains("NOT given to you as sound: it is too long or too large"), "{kept}");
    let deaf = said("d.m4a", "").unwrap();
    assert!(deaf.contains("which you can't hear directly") && deaf.contains("or say that you can't listen to it"), "{deaf}");
    assert!(!deaf.contains("whisper") && !deaf.contains("voice-transcribe"), "it names no tool: {deaf}");
    assert_eq!(said("notes.txt", ""), None);
}

#[test]
fn only_a_refused_recording_counts_as_one() {
    let codex = "Invalid audio data Please remove or replace the affected audio attachment and try again.";
    assert!(refusal(codex, true) && refusal(codex, false), "Codex keeps it: it may come from an earlier turn");
    assert!(refusal("Audio duration exceeds the limit: too long", true) && !refusal("Audio duration exceeds the limit: too long", false));
    let bare = "INVALID_ARGUMENT (code 400): Request contains an invalid argument.";
    assert!(agy_refusal(bare, true, true) && !agy_refusal(bare, true, false) && !agy_refusal(bare, false, true), "only straight after it was given");
    assert!(agy_refusal("unsupported mime type \"audio/mp4\"", true, false));
    for other in ["Prompt is too long", "You have hit your usage limit", "invalid request", "the audio service is busy"] { assert!(!refusal(other, true), "{other}"); }
}
