//! Which of a message's attachments is a recording the agent can be given as sound, and what each program is given
//! (docs/rust-engine/voice-attachments.md; USER 2026-12-22 m515aede9c37f "Only for models that can hear").
//!
//! `give` writes `given` on the attachments of claimed mail rows before anything is rendered, so the words the agent
//! reads, the parts its program is sent and the transcript row all say the same thing. It is never stored on the mail.
use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use orgtree_logged::nolog;
use serde_json::{json, Value};

use super::attached_image;

/// One recording, and all of one delivery's together. A voice note is about 0.8 MB a minute.
pub(crate) const RECORDING_MAX: u64 = 5 * 1024 * 1024;
pub(crate) const DELIVERY_MAX: u64 = 10 * 1024 * 1024;
/// Where the file states its length (M4A, WAV, Ogg): a small file can still be hours long.
pub(crate) const SECONDS_MAX: u64 = 600;

/// What an agent's program and model take besides words.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Senses {
    /// pictures go into a running turn too (at its start they always did, where the program takes any)
    pub pictures_mid_turn: bool,
    /// the model hears: by what Codex reports, and every Gemini model (USER 2026-12-22 m71febbd40bb4)
    pub sound: bool,
}

/// By name (the sent one for a file received through a mail hub), confirmed by the file's own first bytes. WebM is
/// left out: it is a video here.
#[nolog]
fn by_name(attachment: &Value) -> Option<&'static str> {
    let name = attached_image::sent_name(attachment).or_else(|| attachment.get("path").and_then(Value::as_str))?;
    match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "m4a" => Some("audio/mp4"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "ogg" => Some("audio/ogg"),
        // recordings no program here takes as sound
        "aac" => Some("audio/aac"),
        "flac" => Some("audio/flac"),
        _ => None,
    }
}

/// Is this a recording at all? (What the agent is told about it when it isn't given as sound.)
#[nolog]
pub(crate) fn is_recording(attachment: &Value) -> bool {
    by_name(attachment).is_some()
}

#[nolog]
fn is_what_it_says(mime: &str, head: &[u8]) -> bool {
    match mime {
        "audio/mp4" => head.get(4..8) == Some(b"ftyp"),
        "audio/wav" => head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE"),
        "audio/ogg" => head.starts_with(b"OggS"),
        "audio/mpeg" => head.starts_with(b"ID3") || matches!(head, [0xff, b, ..] if b & 0xe0 == 0xe0),
        _ => false,
    }
}

/// The length in seconds, rounded up, where the format states it; None when it doesn't or can't be read.
#[nolog]
fn seconds(mime: &str, bytes: &[u8]) -> Option<u64> {
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as u64);
    let le32 = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as u64);
    match mime {
        "audio/mp4" => {
            // the movie header box: its time scale and duration, 32- or 64-bit by its version
            let at = bytes.windows(4).position(|w| w == b"mvhd")? + 4;
            let (scale, length) = if *bytes.get(at)? == 1 {
                (be32(at + 20)?, u64::from_be_bytes(bytes.get(at + 24..at + 32)?.try_into().ok()?))
            } else {
                (be32(at + 12)?, be32(at + 16)?)
            };
            (scale > 0).then(|| length.div_ceil(scale))
        }
        "audio/wav" => {
            let at = bytes.windows(4).position(|w| w == b"fmt ")?;
            let rate = le32(at + 16)?;
            (rate > 0).then(|| (bytes.len() as u64).div_ceil(rate))
        }
        "audio/ogg" => {
            // the last page's position, in 48 kHz samples for Opus and in the stream's own rate for Vorbis
            let rate = match bytes.windows(7).position(|w| w == b"\x01vorbis") {
                Some(at) => le32(at + 12)?,
                None => 48_000,
            };
            let last = bytes.windows(4).rposition(|w| w == b"OggS")?;
            let position = u64::from_le_bytes(bytes.get(last + 6..last + 14)?.try_into().ok()?);
            (rate > 0 && position != u64::MAX).then(|| position.div_ceil(rate))
        }
        _ => None,
    }
}

/// The recording's bytes when it may be given as sound. A file is read at most up to its limit.
#[nolog]
fn readable(attachment: &Value) -> Option<(&'static str, Vec<u8>)> {
    let mime = by_name(attachment)?;
    let path = attachment.get("path").and_then(Value::as_str)?;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(RECORDING_MAX + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= RECORDING_MAX && is_what_it_says(mime, &bytes) && seconds(mime, &bytes).is_none_or(|s| s <= SECONDS_MAX))
        .then_some((mime, bytes))
}

/// Mark what goes into the agent's context as itself: `given: "sound"` on a recording (`"file"` when a model that
/// hears can't be given this one), `given: "picture"` on a
/// picture of a running turn. A message whose sound the provider refused before (`extra.no_sound`, the turn that
/// failed) keeps its file.
#[nolog]
pub(crate) fn give(rows: &mut [Value], senses: Senses, mid_turn: bool) {
    let mut total = 0;
    for row in rows {
        let refused = row["extra"]["no_sound"].is_i64();
        for a in row.get_mut("attachments").and_then(Value::as_array_mut).into_iter().flatten() {
            let given = if mid_turn && senses.pictures_mid_turn && attached_image::loadable(a) {
                Some("picture")
            } else if senses.sound && !refused {
                readable(a).filter(|(_, b)| total + b.len() as u64 <= DELIVERY_MAX).map(|(_, b)| {
                    total += b.len() as u64;
                    "sound"
                }).or_else(|| is_recording(a).then_some("file"))
            } else {
                None
            };
            if let (Some(given), Some(o)) = (given, a.as_object_mut()) {
                o.insert("given".into(), json!(given));
            }
        }
    }
}

/// The recordings marked by `give`: their type and their bytes in base64.
#[nolog] // recordings
fn marked(attachments: &Value) -> impl Iterator<Item = (&'static str, String)> + '_ {
    attachments.as_array().into_iter().flatten().filter(|a| a["given"] == "sound").filter_map(readable)
        .map(|(mime, bytes)| (mime, base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Codex input items: the bytes with their type, because Codex goes by the extension for a file it is only pointed
/// to, and a received file has none.
#[nolog] // recordings
pub(crate) fn codex_items(attachments: &Value) -> Vec<Value> {
    marked(attachments).map(|(mime, data)| json!({ "type": "audio", "url": format!("data:{mime};base64,{data}") })).collect()
}

/// ACP prompt blocks (Antigravity).
#[nolog] // recordings
pub(crate) fn acp_blocks(attachments: &Value) -> Vec<Value> {
    marked(attachments).map(|(mime, data)| json!({ "type": "audio", "mimeType": mime, "data": data })).collect()
}

/// The line under an attached recording: its place among the sounds sent along, or that it isn't one of them.
#[nolog]
pub(crate) fn line(attachment: &Value, number: &mut usize) -> Option<String> {
    if !is_recording(attachment) { return None; }
    if attachment["given"] == "sound" {
        *number += 1;
        return Some(format!("\n  ↳ a RECORDING, given to you as sound with this delivery (number {number}): listen to it."));
    }
    Some(if attachment["given"] == "file" {
        "\n  ↳ a RECORDING, NOT given to you as sound: it is too long or too large, or in a format you can't be given. \
         Transcribe it with something you already have and may use, or say that you can't listen to it.".into()
    } else {
        "\n  ↳ a RECORDING, which you can't hear directly. Transcribe it with something you already have and may use, \
         or say that you can't listen to it.".into()
    })
}

/// The provider refused what was heard: Codex keeps a refused recording in the conversation and would send it again
/// with every later turn (measured, Codex 0.177.3). `given`: this turn was given a recording.
#[nolog]
pub(crate) fn refusal(error: &str, given: bool) -> bool {
    let e = error.to_lowercase();
    e.contains("affected audio attachment") || (given && e.contains("audio") && ["invalid", "unsupported", "too large", "too long", "duration"].iter().any(|w| e.contains(w)))
}

/// The same for Antigravity. It checks media before it takes them, so what is left is the model's own refusal, a bare
/// `INVALID_ARGUMENT`: about the recording when nothing was answered since it was given (`silent`).
#[nolog]
pub(crate) fn agy_refusal(error: &str, given: bool, silent: bool) -> bool {
    given && (refusal(error, true) || (silent && super::agy::is_agy_invalid_argument_400(error)))
}

#[cfg(test)]
#[path = "attached_sound_tests.rs"]
mod tests;
