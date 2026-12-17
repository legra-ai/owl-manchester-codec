//! [`Word`]: a name token of the document, as the lexer validated it.

use std::ops::Deref;

use rdf_winnow::owl::PrefixedName;

/// A keyword, simple IRI, prefixed name or blank node label as written.
/// The lexer checked it, so resolving it only splits at the recorded colon.
pub(in crate::document) struct Word {
    text: String,
    form: WordForm,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::document) enum WordForm {
    /// No colon: a keyword or a simple IRI.
    Bare,
    /// `prefix:local`, with the colon at this byte index.
    Prefixed(usize),
    /// `_:label`.
    Blank,
}

impl Word {
    pub(super) fn bare(word: &str) -> Self {
        Self {
            text: word.to_owned(),
            form: WordForm::Bare,
        }
    }

    pub(super) fn prefixed(name: PrefixedName<'_>) -> Self {
        let mut text = String::with_capacity(name.prefix().len() + 1 + name.local().len());
        text.push_str(name.prefix());
        text.push(':');
        text.push_str(name.local());
        Self {
            text,
            form: WordForm::Prefixed(name.prefix().len()),
        }
    }

    pub(super) fn blank(label: &str) -> Self {
        Self {
            text: format!("_:{label}"),
            form: WordForm::Blank,
        }
    }

    pub(in crate::document) fn as_str(&self) -> &str {
        &self.text
    }

    pub(in crate::document) fn form(&self) -> WordForm {
        self.form
    }

    pub(in crate::document) fn into_string(self) -> String {
        self.text
    }
}

impl Deref for Word {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}
