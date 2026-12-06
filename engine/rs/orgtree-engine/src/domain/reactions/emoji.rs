//! Pure-Rust Unicode emoji validator and canonicalizer shared with Mail hub 2.9.0
//! and Hubchat 1.7.0 (Section 4.1 of Revision 2 plan; Q2-A approved).
//!
//! Zero external crates. Accepts any single valid Unicode emoji grapheme cluster
//! (<= 32 Unicode scalar values, <= 64 UTF-8 bytes):
//!   - `keycap_seq`: `[0-9#*]` + `[FE0F|FE0E]?` + `U+20E3` -> `<base>\u{FE0F}\u{20E3}`
//!   - `flag_seq`:   exactly 2 Regional Indicators (`U+1F1E6..=U+1F1FF`)
//!   - `tag_seq`:    `U+1F3F4` + 1..=30 tags (`U+E0020..=U+E007E`) + `U+E007F`
//!   - `zwj_seq`:    `elem (U+200D elem)*` where `elem = emoji_base [FE0F|FE0E]? [U+1F3FB..=U+1F3FF]?`
//!
//! Canonicalization per `elem`:
//!   - If a Fitzpatrick skin tone (`U+1F3FB..=U+1F3FF`) is present: `base + tone` (drop `FE0F`/`FE0E`).
//!   - Else if `base` is text-default (`Emoji=Yes, Emoji_Presentation=No`): `base + \u{FE0F}`.
//!   - Else (`Emoji_Presentation=Yes`): `base` (strip redundant `FE0F`/`FE0E`).

pub const MAX_EMOJI_SCALARS: usize = 32;
pub const MAX_EMOJI_BYTES: usize = 64;

const VS15: u32 = 0xFE0E;
const VS16: u32 = 0xFE0F;
const ZWJ: u32 = 0x200D;
const KEYCAP: u32 = 0x20E3;
const BLACK_FLAG: u32 = 0x1F3F4;
const TAG_START: u32 = 0xE0020;
const TAG_END: u32 = 0xE007E;
const TAG_TERM: u32 = 0xE007F;

/// Unicode `Emoji=Yes` excluding ASCII keycap bases (`0-9#*`), Regional Indicators
/// (`1F1E6..=1F1FF`), and Fitzpatrick skin-tone modifiers (`1F3FB..=1F3FF`).
/// Sorted inclusive ranges for O(log N) lookup.
const EMOJI_BASES: &[(u32, u32)] = &[
    (0x00A9, 0x00A9), (0x00AE, 0x00AE), (0x203C, 0x203C), (0x2049, 0x2049),
    (0x2122, 0x2122), (0x2139, 0x2139), (0x2194, 0x2199), (0x21A9, 0x21AA),
    (0x231A, 0x231B), (0x2328, 0x2328), (0x23CF, 0x23CF), (0x23E9, 0x23F3),
    (0x23F8, 0x23FA), (0x24C2, 0x24C2), (0x25AA, 0x25AB), (0x25B6, 0x25B6),
    (0x25C0, 0x25C0), (0x25FB, 0x25FE), (0x2600, 0x2604), (0x260E, 0x260E),
    (0x2611, 0x2611), (0x2614, 0x2615), (0x2618, 0x2618), (0x261D, 0x261D),
    (0x2620, 0x2620), (0x2622, 0x2623), (0x2626, 0x2626), (0x262A, 0x262A),
    (0x262E, 0x262F), (0x2638, 0x263A), (0x2640, 0x2640), (0x2642, 0x2642),
    (0x2648, 0x2653), (0x265F, 0x2660), (0x2663, 0x2663), (0x2665, 0x2666),
    (0x2668, 0x2668), (0x267B, 0x267B), (0x267E, 0x267F), (0x2692, 0x2697),
    (0x2699, 0x2699), (0x269B, 0x269C), (0x26A0, 0x26A1), (0x26A7, 0x26A7),
    (0x26AA, 0x26AB), (0x26B0, 0x26B1), (0x26BD, 0x26BE), (0x26C4, 0x26C5),
    (0x26C8, 0x26C8), (0x26CE, 0x26CF), (0x26D1, 0x26D1), (0x26D3, 0x26D4),
    (0x26E9, 0x26EA), (0x26F0, 0x26F5), (0x26F7, 0x26FA), (0x26FD, 0x26FD),
    (0x2702, 0x2702), (0x2705, 0x2705), (0x2708, 0x270D), (0x270F, 0x270F),
    (0x2712, 0x2712), (0x2714, 0x2714), (0x2716, 0x2716), (0x271D, 0x271D),
    (0x2721, 0x2721), (0x2728, 0x2728), (0x2733, 0x2734), (0x2744, 0x2744),
    (0x2747, 0x2747), (0x274C, 0x274C), (0x274E, 0x274E), (0x2753, 0x2755),
    (0x2757, 0x2757), (0x2763, 0x2764), (0x2795, 0x2797), (0x27A1, 0x27A1),
    (0x27B0, 0x27B0), (0x27BF, 0x27BF), (0x2934, 0x2935), (0x2B05, 0x2B07),
    (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55), (0x3030, 0x3030),
    (0x303D, 0x303D), (0x3297, 0x3297), (0x3299, 0x3299), (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF), (0x1F170, 0x1F171), (0x1F17E, 0x1F17F), (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A), (0x1F201, 0x1F202), (0x1F21A, 0x1F21A), (0x1F22F, 0x1F22F),
    (0x1F232, 0x1F23A), (0x1F250, 0x1F251), (0x1F300, 0x1F321), (0x1F324, 0x1F393),
    (0x1F396, 0x1F397), (0x1F399, 0x1F39B), (0x1F39E, 0x1F3F0), (0x1F3F3, 0x1F3F5),
    (0x1F3F7, 0x1F3FA), (0x1F400, 0x1F4FD), (0x1F4FF, 0x1F53D), (0x1F549, 0x1F54E),
    (0x1F550, 0x1F567), (0x1F56F, 0x1F570), (0x1F573, 0x1F57A), (0x1F587, 0x1F587),
    (0x1F58A, 0x1F58D), (0x1F590, 0x1F590), (0x1F595, 0x1F596), (0x1F5A4, 0x1F5A5),
    (0x1F5A8, 0x1F5A8), (0x1F5B1, 0x1F5B2), (0x1F5BC, 0x1F5BC), (0x1F5C2, 0x1F5C4),
    (0x1F5D1, 0x1F5D3), (0x1F5DC, 0x1F5DE), (0x1F5E1, 0x1F5E1), (0x1F5E3, 0x1F5E3),
    (0x1F5E8, 0x1F5E8), (0x1F5EF, 0x1F5EF), (0x1F5F3, 0x1F5F3), (0x1F5FA, 0x1F64F),
    (0x1F680, 0x1F6C5), (0x1F6CB, 0x1F6D2), (0x1F6D5, 0x1F6D7), (0x1F6DC, 0x1F6E5),
    (0x1F6E9, 0x1F6E9), (0x1F6EB, 0x1F6EC), (0x1F6F0, 0x1F6F0), (0x1F6F3, 0x1F6FC),
    (0x1F7E0, 0x1F7EB), (0x1F7F0, 0x1F7F0), (0x1F90C, 0x1F93A), (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF), (0x1FA70, 0x1FA7C), (0x1FA80, 0x1FA89), (0x1FA8F, 0x1FAC6),
    (0x1FACE, 0x1FADC), (0x1FADF, 0x1FAE9), (0x1FAF0, 0x1FAF8),
];

/// Unicode `Emoji_Presentation=Yes` (sorted inclusive ranges).
const EMOJI_PRESENTATION: &[(u32, u32)] = &[
    (0x231A, 0x231B), (0x23E9, 0x23EC), (0x23F0, 0x23F0), (0x23F3, 0x23F3),
    (0x25FD, 0x25FE), (0x2614, 0x2615), (0x2648, 0x2653), (0x267F, 0x267F),
    (0x2693, 0x2693), (0x26A1, 0x26A1), (0x26AA, 0x26AB), (0x26BD, 0x26BE),
    (0x26C4, 0x26C5), (0x26CE, 0x26CE), (0x26D4, 0x26D4), (0x26EA, 0x26EA),
    (0x26F2, 0x26F3), (0x26F5, 0x26F5), (0x26FA, 0x26FA), (0x26FD, 0x26FD),
    (0x2705, 0x2705), (0x270A, 0x270B), (0x2728, 0x2728), (0x274C, 0x274C),
    (0x274E, 0x274E), (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797),
    (0x27B0, 0x27B0), (0x27BF, 0x27BF), (0x2B1B, 0x2B1C), (0x2B50, 0x2B50),
    (0x2B55, 0x2B55), (0x1F004, 0x1F004), (0x1F0CF, 0x1F0CF), (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A), (0x1F1E6, 0x1F1FF), (0x1F201, 0x1F201), (0x1F21A, 0x1F21A),
    (0x1F22F, 0x1F22F), (0x1F232, 0x1F236), (0x1F238, 0x1F23A), (0x1F250, 0x1F251),
    (0x1F300, 0x1F320), (0x1F32D, 0x1F335), (0x1F337, 0x1F37C), (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA), (0x1F3CF, 0x1F3D3), (0x1F3E0, 0x1F3F0), (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E), (0x1F440, 0x1F440), (0x1F442, 0x1F4FC), (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E), (0x1F550, 0x1F567), (0x1F57A, 0x1F57A), (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4), (0x1F5FB, 0x1F64F), (0x1F680, 0x1F6C5), (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2), (0x1F6D5, 0x1F6D7), (0x1F6DC, 0x1F6DF), (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC), (0x1F7E0, 0x1F7EB), (0x1F7F0, 0x1F7F0), (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945), (0x1F947, 0x1F9FF), (0x1FA70, 0x1FA7C), (0x1FA80, 0x1FA89),
    (0x1FA8F, 0x1FAC6), (0x1FACE, 0x1FADC), (0x1FADF, 0x1FAE9), (0x1FAF0, 0x1FAF8),
];

#[nolog]
fn in_ranges(cp: u32, ranges: &[(u32, u32)]) -> bool {
    ranges
        .binary_search_by(|&(lo, hi)| {
            if cp < lo {
                std::cmp::Ordering::Greater
            } else if cp > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

#[nolog]
fn is_keycap_base(cp: u32) -> bool {
    cp == '#' as u32 || cp == '*' as u32 || (cp >= '0' as u32 && cp <= '9' as u32)
}

#[nolog]
fn is_regional_indicator(cp: u32) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&cp)
}

#[nolog]
fn is_skin_tone(cp: u32) -> bool {
    (0x1F3FB..=0x1F3FF).contains(&cp)
}

#[nolog]
fn is_emoji_base(cp: u32) -> bool {
    in_ranges(cp, EMOJI_BASES)
}

#[nolog]
fn is_emoji_presentation(cp: u32) -> bool {
    in_ranges(cp, EMOJI_PRESENTATION)
}

/// Parse one `elem = emoji_base [FE0F|FE0E]? [U+1F3FB..=U+1F3FF]?` at `chars[*i..]`
/// and append its canonical representation to `out`.
#[nolog]
fn parse_elem(chars: &[char], i: &mut usize, out: &mut String) -> bool {
    let Some(&base) = chars.get(*i) else { return false };
    let bcp = base as u32;
    if !is_emoji_base(bcp) {
        return false;
    }
    *i += 1;
    // Optional variation selector (FE0F or FE0E)
    if let Some(&next) = chars.get(*i) {
        let ncp = next as u32;
        if ncp == VS16 || ncp == VS15 {
            *i += 1;
        }
    }
    // Optional Fitzpatrick skin tone modifier
    let mut tone: Option<char> = None;
    if let Some(&next) = chars.get(*i) {
        if is_skin_tone(next as u32) {
            tone = Some(next);
            *i += 1;
        }
    }
    out.push(base);
    if let Some(t) = tone {
        out.push(t);
    } else if !is_emoji_presentation(bcp) {
        out.push('\u{FE0F}');
    }
    true
}

/// Validate that `raw` is a single valid Unicode emoji grapheme cluster and return
/// its canonical UTF-8 representation.
#[nolog]
pub fn canonicalize(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("emoji must not be empty".into());
    }
    if raw.len() > MAX_EMOJI_BYTES {
        return Err(format!("emoji exceeds {MAX_EMOJI_BYTES} UTF-8 bytes"));
    }
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() > MAX_EMOJI_SCALARS {
        return Err(format!("emoji exceeds {MAX_EMOJI_SCALARS} Unicode scalar values"));
    }
    // Reject any ASCII whitespace, control, bidi, or Unicode noncharacter immediately.
    for &c in &chars {
        let cp = c as u32;
        if c.is_whitespace() || c.is_control()
            || (0x202A..=0x202E).contains(&cp)
            || (0x2066..=0x2069).contains(&cp)
            || cp == 0x200E || cp == 0x200F
            || (0xFDD0..=0xFDEF).contains(&cp)
            || (cp & 0xFFFE) == 0xFFFE
        {
            return Err("emoji contains disallowed whitespace, control, or formatting characters".into());
        }
    }

    let first = chars[0] as u32;

    // 1. Keycap sequence: [0-9#*] [FE0F|FE0E]? U+20E3 -> <base>\u{FE0F}\u{20E3}
    if is_keycap_base(first) {
        let valid = match chars.len() {
            2 => chars[1] as u32 == KEYCAP,
            3 => matches!(chars[1] as u32, VS16 | VS15) && chars[2] as u32 == KEYCAP,
            _ => false,
        };
        if valid {
            let mut out = String::with_capacity(8);
            out.push(chars[0]);
            out.push('\u{FE0F}');
            out.push('\u{20E3}');
            return Ok(out);
        }
        return Err("invalid keycap emoji sequence".into());
    }

    // 2. Flag sequence: exactly 2 Regional Indicators
    if is_regional_indicator(first) {
        if chars.len() == 2 && is_regional_indicator(chars[1] as u32) {
            return Ok(raw.to_string());
        }
        return Err("flag emoji must be exactly two regional indicator symbols".into());
    }

    // 3. Tag sequence (subdivision flags, e.g. 🏴󠁧󠁢󠁳󠁣󠁴󠁿): U+1F3F4 + 1..=30 tags + U+E007F
    if first == BLACK_FLAG && chars.len() > 1 && (TAG_START..=TAG_END).contains(&(chars[1] as u32)) {
        let last = *chars.last().unwrap() as u32;
        let tags = &chars[1..chars.len() - 1];
        if last == TAG_TERM
            && !tags.is_empty()
            && tags.len() <= 30
            && tags.iter().all(|&c| (TAG_START..=TAG_END).contains(&(c as u32)))
        {
            return Ok(raw.to_string());
        }
        return Err("invalid emoji tag sequence".into());
    }

    // 4. ZWJ sequence (including single emoji): elem (U+200D elem)*
    let mut out = String::with_capacity(raw.len() + 6);
    let mut i = 0usize;
    if !parse_elem(&chars, &mut i, &mut out) {
        return Err("emoji must be a single valid Unicode emoji".into());
    }
    while i < chars.len() {
        if chars[i] as u32 != ZWJ {
            return Err("reaction must be a single Unicode emoji".into());
        }
        i += 1;
        out.push('\u{200D}');
        if !parse_elem(&chars, &mut i, &mut out) {
            return Err("invalid ZWJ emoji sequence".into());
        }
    }
    if out.len() > MAX_EMOJI_BYTES || out.chars().count() > MAX_EMOJI_SCALARS {
        return Err("canonical emoji exceeds maximum length".into());
    }
    Ok(out)
}
