//! Bounded staging before admission. Do not expose a prefix or mark a job
//! complete until the full stream has passed its length and digest checks.
use super::*;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PREFIX: usize = 20_000;

#[derive(Default)]
struct Preview {
    carry: Vec<u8>,
    text: String,
    left: usize,
}

#[nolog]
impl Preview {
    fn push(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(!bytes.contains(&0), "NUL in copy text");
        self.carry.extend_from_slice(bytes);
        let split = match std::str::from_utf8(&self.carry) {
            Ok(_) => self.carry.len(),
            Err(bad) if bad.error_len().is_none() => bad.valid_up_to(),
            Err(_) => anyhow::bail!("invalid copy text"),
        };
        if self.left > 0 {
            for ch in std::str::from_utf8(&self.carry[..split])?.chars().take(self.left) {
                self.text.push(ch);
                self.left -= 1;
            }
        }
        self.carry.drain(..split);
        Ok(())
    }
}

pub(super) struct Measure {
    expected: u64,
    used: u64,
    hash: Sha256,
    text: Option<Preview>,
}

#[nolog]
impl Measure {
    pub fn new(expected: u64, body: bool) -> Self {
        Self {
            expected,
            used: 0,
            hash: Sha256::new(),
            text: body.then(|| Preview {
                left: PREFIX,
                ..Preview::default()
            }),
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<()> {
        self.used = self.used.checked_add(bytes.len() as u64).context("bad byte count")?;
        ensure!(self.used <= self.expected, "copy exceeds declared length");
        if let Some(text) = &mut self.text {
            text.push(bytes)?;
        }
        self.hash.update(bytes);
        Ok(())
    }

    pub fn finish(self) -> Result<(String, String)> {
        ensure!(self.used == self.expected, "incomplete copy");
        let prefix = match self.text {
            Some(text) => {
                ensure!(text.carry.is_empty(), "truncated UTF-8 scalar");
                text.text
            }
            None => String::new(),
        };
        Ok((hex::encode(self.hash.finalize()), prefix))
    }
}

pub(super) struct Scratch {
    pub id: String,
    dir: Option<PathBuf>,
    created: usize,
}

#[nolog]
impl Scratch {
    pub fn new() -> Self {
        Self {
            id: crate::util::uid("incoming"),
            dir: None,
            created: 0,
        }
    }
    pub fn created(&self) -> usize {
        self.created
    }
    pub fn retain(&mut self) {
        // The DB commit may already have succeeded if its response is lost.
        self.dir = None;
    }
    pub async fn fetch(
        &mut self,
        e: &Engine,
        p: &Part,
        scope: &Session,
        path: &[&str],
        size: u64,
        body: bool,
    ) -> Result<(String, String)> {
        ensure!(scope.current(e, p));
        let mut url = reqwest::Url::parse(&scope.address)?;
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid hub URL"))?
            .pop_if_empty()
            .extend(path.iter().copied());
        let req = HTTP
            .get(url.clone())
            .timeout(FILE_TIMEOUT)
            .header("X-Org-Auth", p.auth())
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        let mut response = transport::send_for(e, req).await?;
        ensure!(
            response.status() == 200
                && response.url() == &url
                && response.content_length().is_none_or(|n| n == size)
                && response
                    .headers()
                    .get(reqwest::header::CONTENT_ENCODING)
                    .is_none_or(|v| v == "identity"),
            "unusable copy response"
        );
        if self.dir.is_none() {
            let parent = e.cfg.path("uploads").join(&p.slug).join("@org-inbox");
            tokio::fs::create_dir_all(&parent).await?;
            let dir = parent.join(&self.id);
            tokio::fs::create_dir(&dir).await?;
            self.dir = Some(dir);
        }
        let file_path = self
            .dir
            .as_ref()
            .context("missing stage")?
            .join(format!("{}.part", self.created));
        let mut file = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(file_path)
            .await?;
        self.created += 1;
        let mut measure = Measure::new(size, body);
        while let Some(chunk) = response.chunk().await? {
            measure.push(&chunk)?;
            file.write_all(&chunk).await?;
        }
        let measured = measure.finish()?;
        file.flush().await?;
        file.sync_all().await?;
        ensure!(scope.current(e, p));
        Ok(measured)
    }
}

#[nolog]
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            for n in 0..self.created {
                let _ = std::fs::remove_file(dir.join(format!("{n}.part")));
            }
            let _ = std::fs::remove_dir(dir);
        }
    }
}

// Re-check even complete/resumed rows. For short text use the very bytes
// checked here, and derive any long-body preview from this read as well.
#[nolog]
pub(in crate::net) async fn read_body(path: &Path, size: u64, digest: &str) -> Result<String> {
    read_complete(tokio::fs::File::open(path).await?, size, digest).await
}

#[nolog]
pub(super) async fn read_complete(
    mut file: impl tokio::io::AsyncRead + Unpin,
    size: u64,
    digest: &str,
) -> Result<String> {
    let mut buf = vec![0; 65536];
    let mut short = Vec::new();
    let mut measure = Measure::new(size, true);
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        measure.push(&buf[..n])?;
        if size <= WHOLE_BODY_INLINE {
            short.extend_from_slice(&buf[..n]);
        }
    }
    let (hash, preview) = measure.finish()?;
    if hash != digest {
        return Err(transfers::permanent("body differs from accepted message"));
    }
    Ok(if size <= WHOLE_BODY_INLINE {
        String::from_utf8(short)?
    } else {
        preview
    })
}
