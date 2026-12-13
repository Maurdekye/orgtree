use super::*;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(crate::util::uid("html-asset-error-"));
        std::fs::create_dir_all(&dir).unwrap();
        Self(crate::config::strip_verbatim(
            &std::fs::canonicalize(dir).unwrap(),
        ))
    }
    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Only this test's uniquely created directory, never a caller's path.
        let root =
            crate::config::strip_verbatim(&std::fs::canonicalize(std::env::temp_dir()).unwrap());
        assert_eq!(self.0.parent(), Some(root.as_path()));
        assert!(self
            .0
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("html-asset-error-"));
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn diagnostic(error: anyhow::Error) -> String {
    // Match orgtree_present's tool boundary, including its UserError path.
    match error.downcast_ref::<crate::domain::UserError>() {
        Some(error) => error.to_string(),
        None => format!("{error:#}"),
    }
}
fn assert_asset_error(source: &Path, raw: &str, resolved: &Path, referring: &Path) {
    let error =
        diagnostic(capture(source).expect_err("missing/unreadable local assets must refuse"));
    assert!(
        error.contains(raw),
        "missing reference as written {raw:?}: {error}"
    );
    // Canonical parents use native separators; an expected join can retain
    // '/' on Windows. Both spellings identify the same resolved file.
    let paths = error.replace('\\', "/");
    assert!(
        paths.contains(&resolved.display().to_string().replace('\\', "/")),
        "missing resolved path {}: {error}",
        resolved.display()
    );
    assert!(
        paths.contains(&referring.display().to_string().replace('\\', "/")),
        "missing referring file {}: {error}",
        referring.display()
    );
}

#[test]
fn missing_link_href_names_reference_resolved_path_and_html() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        r#"<link rel="stylesheet" href="missing/site.css">"#,
    );
    assert_asset_error(
        &source,
        "missing/site.css",
        &f.0.join("missing/site.css"),
        &source,
    );
}
#[test]
fn missing_inline_import_names_katex_and_html() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        "<style>@import 'katex/dist/katex.min.css';</style>",
    );
    assert_asset_error(
        &source,
        "katex/dist/katex.min.css",
        &f.0.join("katex/dist/katex.min.css"),
        &source,
    );
}
#[test]
fn missing_nested_import_names_its_css_not_just_the_entry_html() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        r#"<link rel="stylesheet" href="styles/site.css">"#,
    );
    let css = f.write("styles/site.css", "@import 'katex/dist/katex.min.css';");
    assert_asset_error(
        &source,
        "katex/dist/katex.min.css",
        &f.0.join("styles/katex/dist/katex.min.css"),
        &css,
    );
}
#[test]
fn missing_css_url_names_its_css_and_original_query() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        r#"<link rel="stylesheet" href="styles/site.css">"#,
    );
    let css = f.write(
        "styles/site.css",
        "p { background: url('missing%20image.png?v=2#mask') }",
    );
    assert_asset_error(
        &source,
        "missing%20image.png?v=2#mask",
        &f.0.join("styles/missing image.png"),
        &css,
    );
}
#[test]
fn missing_src_keeps_reference_entities_as_written() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        r#"<img src="missing%20image.png?v=1&amp;x=2">"#,
    );
    assert_asset_error(
        &source,
        "missing%20image.png?v=1&amp;x=2",
        &f.0.join("missing image.png"),
        &source,
    );
}
#[test]
fn directory_asset_keeps_context_at_the_user_error_boundary() {
    let f = Fixture::new();
    let source = f.write("mockup.html", r#"<script src="not-a-file"></script>"#);
    std::fs::create_dir(f.0.join("not-a-file")).unwrap();
    assert_asset_error(&source, "not-a-file", &f.0.join("not-a-file"), &source);
}
#[test]
fn successful_capture_still_inlines_nested_local_assets() {
    let f = Fixture::new();
    let source = f.write(
        "mockup.html",
        r#"<link rel="stylesheet" href="styles/site.css"><img src="image.png">"#,
    );
    f.write(
        "styles/site.css",
        "@import 'base.css';p{background:url('mark.svg')}",
    );
    f.write("styles/base.css", "p{color:red}");
    f.write("styles/mark.svg", "<svg></svg>");
    f.write("image.png", "synthetic image bytes");
    let bundle = capture(&source).unwrap();
    assert!(bundle.preview.contains("data:text/css;base64,"));
    assert!(bundle.preview.contains("data:image/png;base64,"));
    assert!(bundle.download.is_some());
}
#[test]
fn protected_assets_still_refuse_instead_of_being_read() {
    let f = Fixture::new();
    let source = f.write("mockup.html", r#"<script src=".env"></script>"#);
    f.write(".env", "synthetic protected content");
    let error = capture(&source).unwrap_err();
    assert!(matches!(
        error.downcast_ref(),
        Some(crate::domain::UserError::Forbidden(_))
    ));
}

// 2026-12-11: orgtree_present of a 14 MB report (216 images) took about a
// second per image and left the live engine unanswered until its liveness
// check killed it. A synthetic bundle of the same shape, smaller.
const IMAGES: usize = 200;
const IMAGE_BYTES: usize = 16 * 1024;

/// `index.html` naming `IMAGES` distinct pseudo-random "png" files.
fn image_bundle(f: &Fixture) -> PathBuf {
    let mut html = String::from("<!doctype html><html><body>\n");
    for i in 0..IMAGES {
        let mut x = (i as u32).wrapping_mul(2_654_435_761).wrapping_add(1);
        let data: Vec<u8> = (0..IMAGE_BYTES)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let name = format!("img/shot_{i:03}.png");
        let path = f.0.join(&name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        html.push_str(&format!("<img src=\"{name}\" alt=\"shot {i}\">\n"));
    }
    html.push_str("</body></html>\n");
    f.write("index.html", &html)
}

fn head(line: &str) -> &str {
    &line[..line.char_indices().nth(240).map(|(i, _)| i).unwrap_or(line.len())]
}

#[tokio::test]
async fn bundling_two_hundred_images_logs_sizes_not_their_bytes() {
    let f = Fixture::new();
    let source = image_bundle(&f);
    let log = crate::trace::LogCapture::start().await;
    let started = std::time::Instant::now();
    let bundle = capture(&source).unwrap();
    let took = started.elapsed();
    let text = log.finish().await;
    assert_eq!(
        bundle.preview.matches("data:image/png;base64,").count(),
        IMAGES
    );
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("domain.html_bundle."))
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("domain.html_bundle.uri(path=")),
        "the helpers stay logged"
    );
    for l in &lines {
        // the captured files, the bytes read and the archive: sizes only
        assert!(!l.contains("files={"), "asset map rendered: {}", head(l));
        assert!(!l.contains("data=["), "bytes rendered: {}", head(l));
        assert!(!l.contains("-> Ok(["), "bytes rendered: {}", head(l));
        assert!(!l.contains("download: Some(["), "archive rendered: {}", head(l));
    }
    assert!(
        took < std::time::Duration::from_secs(20),
        "{IMAGES} images of {IMAGE_BYTES} bytes took {took:?} with call logging on"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn presenting_a_large_html_bundle_leaves_the_runtime_answering() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use tracing::instrument::WithSubscriber;
    let f = Fixture::new();
    let source = image_bundle(&f);
    let data = f.0.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let engine = crate::engine::Engine::for_tests(data);
    let org = crate::orgs::provisional(1, "bundle-org".into(), "bundle-org".into(), "Bundle org".into());
    let p = crate::domain::docs::Presenter {
        id: 1,
        name: "presenter".into(),
        may_present: true,
        org_headless: false,
        scratch: f.0.clone(),
        dirs: vec![],
        reports: vec![],
    };
    // as on the live engine: call logging on wherever the present runs
    let log = crate::trace::LogCapture::start().await;
    let ticks = std::sync::Arc::new(AtomicU64::new(0));
    let ticker = {
        let ticks = ticks.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                ticks.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    let args = serde_json::json!({ "title": "Two hundred images", "path": source.to_string_lossy() });
    let started = std::time::Instant::now();
    // on the runtime's only worker, as one tool call among many
    let present = tokio::spawn(
        async move {
            crate::domain::docs::present(&engine, &org, &p, &args)
                .await
                .map(|_| ())
        }
        .with_subscriber(log.dispatch()),
    );
    let outcome = present.await.unwrap();
    let took = started.elapsed();
    let ran = ticks.load(Ordering::SeqCst);
    ticker.abort();
    let _ = log.finish().await;
    // no database here: the present ends at the pool, after the bundle
    let error = format!("{:#}", outcome.expect_err("no database to store it in"));
    assert!(!error.contains("HTML"), "the bundle itself failed: {error}");
    assert!(
        took < std::time::Duration::from_millis(250) || ran * 50 >= took.as_millis() as u64,
        "a timer task ran {ran} times in the {took:?} the present took: the bundle held the runtime's only worker"
    );
}
