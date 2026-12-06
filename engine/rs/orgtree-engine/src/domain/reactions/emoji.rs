//! Pure-Rust Unicode emoji validator and canonicalizer shared with Mail hub 2.9.0
//! and Hubchat 1.7.0 (Section 4.1 of Revision 2 plan).

pub const MAX_EMOJI_SCALARS: usize = 32;
pub const MAX_EMOJI_BYTES: usize = 64;

/// Validate that `raw` is a single Unicode emoji grapheme cluster and return its
/// canonical UTF-8 form.
#[nolog]
pub fn canonicalize(_raw: &str) -> Result<String, String> {
    Err("not implemented".into())
}
