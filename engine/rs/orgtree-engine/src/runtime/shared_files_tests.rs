//! A recording or picture shared between agents becomes an attachment of the delivery only for a recipient that may
//! read it, and only while it is the file that was sent.
use super::*;
use std::path::PathBuf;

#[nolog]
fn reader(root: &Path, scratch: &str, reports: &[&str]) -> Presenter {
    Presenter { id: 1, name: scratch.into(), may_present: false, org_headless: false, scratch: root.join(scratch),
        dirs: vec![root.join("shared").to_string_lossy().into_owned()], reports: reports.iter().map(|r| root.join(r)).collect() }
}

struct Folder(PathBuf);
#[nolog]
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[nolog]
fn given(reader: &Presenter, files: &[&Value]) -> Vec<Value> {
    let mut rows = vec![json!({ "extra": { "shared_files": files }, "attachments": [] }), json!({ "extra": {}, "attachments": [] })];
    add_for(reader, &mut rows);
    assert_eq!(rows[1]["attachments"], json!([]), "other mail keeps its attachments");
    rows[0]["attachments"].as_array().unwrap().clone()
}

#[test]
fn a_shared_recording_is_given_to_who_may_read_it_while_it_is_the_same_file() {
    let made = std::env::temp_dir().join(crate::util::uid("shared-files"));
    for d in ["shared", "sender", "peer", "boss"] { std::fs::create_dir_all(made.join(d)).unwrap(); }
    let root = Folder(crate::config::strip_verbatim(&std::fs::canonicalize(&made).unwrap()));
    let file = |at: &str, bytes: &[u8]| { let p = root.0.join(at); std::fs::write(&p, bytes).unwrap(); noted(&p) };
    let voice = file("shared/voice.m4a", b"....ftyp").unwrap();
    let photo = file("shared/photo.png", b"\x89PNG\r\n\x1a\n").unwrap();
    let private = file("sender/own.m4a", b"....ftyp").unwrap();
    assert_eq!(file("shared/notes.txt", b"words"), None, "other files are paths only");

    let peer = reader(&root.0, "peer", &[]);
    let got = given(&peer, &[&voice, &photo, &private]);
    assert_eq!(got.iter().map(|a| a["name"].as_str().unwrap()).collect::<Vec<_>>(), ["voice.m4a", "photo.png"], "not from a folder it can't read");
    assert_eq!(got[0], json!({ "name": "voice.m4a", "path": voice["path"], "bytes": 8 }));
    assert_eq!(given(&reader(&root.0, "boss", &["sender"]), &[&private]).len(), 1, "a superior reads its reports' folders");

    std::fs::write(root.0.join("shared/voice.m4a"), b"....ftyp, another").unwrap();
    std::fs::remove_file(root.0.join("shared/photo.png")).unwrap();
    assert!(given(&peer, &[&voice, &photo]).is_empty(), "changed or gone: the path is all there is");
}
