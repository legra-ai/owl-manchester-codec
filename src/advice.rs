//! [`Advice`]: what to write in place of text that is refused.

use std::fmt;

/// What to write in place of text that is refused. The errors of a document
/// and of a single expression say it in the same words.
#[derive(Clone, Copy)]
pub(crate) enum Advice<'a> {
    /// The character behind a backslash in a string.
    Escape(char),
    /// A character of a full IRI.
    IriCharacter(char),
    /// A keyword where a name has to stand.
    Keyword(&'a str),
}

impl Advice<'_> {
    /// Whether `keyword` is an operator of an expression.
    fn is_operator(keyword: &str) -> bool {
        matches!(
            keyword,
            "inverse"
                | "not"
                | "and"
                | "or"
                | "that"
                | "some"
                | "only"
                | "value"
                | "Self"
                | "min"
                | "max"
                | "exactly"
        )
    }
}

impl fmt::Display for Advice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Escape(character) if character.is_control() || character.is_whitespace() => {
                write!(
                    f,
                    "a backslash before U+{:04X} is not allowed in a string",
                    u32::from(character)
                )?;
                f.write_str(r#"; only `\"` and `\\` are allowed"#)
            }
            Self::Escape(character) => write!(
                f,
                r#"`\{character}` is not allowed in a string; only `\"` and `\\` are allowed"#
            ),
            Self::IriCharacter(character) => write!(
                f,
                "`{character}` is not allowed in an IRI here; write `%{:02X}`",
                u32::from(character)
            ),
            // Its writer may well mean the operator.
            Self::Keyword(keyword) if Self::is_operator(keyword) => write!(
                f,
                "`{keyword}` cannot stand here; for a name, write `:{keyword}`"
            ),
            Self::Keyword(keyword) => {
                write!(
                    f,
                    "`{keyword}` is a keyword; for a name, write `:{keyword}`"
                )
            }
        }
    }
}
