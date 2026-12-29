//! Why a string or a full IRI is refused, for an error that says what to write.

use iri_rfc3987::Iri;

use super::LexFailure;

/// Characters that no part of an IRI behind the authority may have as they are.
/// A blank, a quotation mark or `<` is not here: there `>` may be missing. Nor
/// is a backslash, which can be the start of an escape.
const NEVER_IN_AN_IRI: [char; 7] = ['[', ']', '{', '}', '|', '^', '`'];

impl LexFailure {
    /// Why the string at the start of `window` is refused.
    ///
    /// `is_partial`: more bytes can follow.
    #[cold]
    pub(super) fn in_string(window: &[u8], is_partial: bool) -> Option<Self> {
        let mut at = 1;
        loop {
            at += window.get(at..)?.iter().position(|byte| *byte == b'\\')?;
            match window.get(at + 1)? {
                b'"' | b'\\' => at += 2,
                _ => return Some(Self::escape(&window[at + 1..], at, is_partial)),
            }
        }
    }

    /// The backslash at `at` has `behind` after it.
    fn escape(behind: &[u8], at: usize, is_partial: bool) -> Self {
        let first = &behind[..behind.len().min(4)];
        let valid = match core::str::from_utf8(first) {
            Ok(text) => text,
            Err(error) if error.valid_up_to() > 0 => {
                core::str::from_utf8(&first[..error.valid_up_to()]).unwrap_or_default()
            }
            // The rest of the character has not been read yet.
            Err(error) if error.error_len().is_none() && is_partial => return Self::Incomplete,
            Err(_) => return Self::Utf8,
        };
        valid
            .chars()
            .next()
            .map_or(Self::Utf8, |character| Self::Escape { character, at })
    }

    /// Why the full IRI at the start of `window` is refused, if the text is an
    /// IRI once such a character is written with `%`.
    #[cold]
    pub(super) fn in_full_iri(window: &[u8]) -> Option<Self> {
        let body = window.strip_prefix(b"<")?;
        let end = body.iter().position(|byte| *byte == b'>')?;
        let text = core::str::from_utf8(&body[..end]).ok()?;
        // In the authority, `[` starts an IPv6 address.
        let authority = text.find("//").map_or(0, |at| at + 2);
        let start = match authority {
            0 => 0,
            _ => authority + text[authority..].find(['/', '?', '#'])?,
        };
        let (at, character) = text[start..]
            .char_indices()
            .find(|(_, character)| NEVER_IN_AN_IRI.contains(character))?;
        let mut repaired = text[..start].to_owned();
        for character in text[start..].chars() {
            if NEVER_IN_AN_IRI.contains(&character) {
                repaired.push_str(&format!("%{:02X}", u32::from(character)));
            } else {
                repaired.push(character);
            }
        }
        Iri::parse(repaired.as_str()).ok()?;
        Some(Self::IriCharacter {
            character,
            at: 1 + start + at,
        })
    }
}
