//! `fetch` of a file (lead ma4397de165a9, point 10): the org's kept copy lies under `uploads/<org>/@feeds/...`,
//! which is in no agent's folder list (`runtime::actor`, `scope::claude_dirs`). The path the tool returns must lie in
//! a folder the agent may read: its own working folder's `feeds/`, as a post's text already does (`body_file`).

use super::agent_copy;

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("orgtree-feed-fetch-{tag}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_fetched_file_is_returned_inside_the_agents_own_folder() {
    let uploads = tmp("uploads");
    let kept_dir = uploads.join("@feeds").join("7").join("p12").join("f1");
    std::fs::create_dir_all(&kept_dir).unwrap();
    let kept = kept_dir.join("report.pdf");
    std::fs::write(&kept, b"the post's bytes").unwrap();
    let own = tmp("own").join("feeds");

    let got = agent_copy(&kept, &own, "lobby", "p12", "f1").unwrap();
    assert!(got.starts_with(&own), "the returned path {got:?} lies in the agent's feeds/ folder {own:?}");
    assert_eq!(std::fs::read(&got).unwrap(), b"the post's bytes", "the copy holds the kept bytes");
    assert!(got.file_name().unwrap().to_string_lossy().ends_with("report.pdf"), "the kept name stays: {got:?}");

    // a second fetch finds the same place, and an agent's change to its copy never reaches the org's kept copy
    std::fs::write(&got, b"changed by the agent").unwrap();
    let again = agent_copy(&kept, &own, "lobby", "p12", "f1").unwrap();
    assert_eq!(again, got);
    assert_eq!(std::fs::read(&again).unwrap(), b"the post's bytes", "a fetch again gives the post's bytes");
    assert_eq!(std::fs::read(&kept).unwrap(), b"the post's bytes", "the kept copy is untouched");

    let _ = std::fs::remove_dir_all(&uploads);
    let _ = std::fs::remove_dir_all(own.parent().unwrap());
}
