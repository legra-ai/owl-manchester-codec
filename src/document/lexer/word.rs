//! [`Word`]: a name token of the document, as the lexer validated it.

use std::borrow::Cow;
use std::ops::Deref;

use rdf_winnow::owl::PrefixedName;

use crate::keyword;

/// A keyword, simple IRI, prefixed name or blank node label as written.
/// The lexer checked it, so resolving it only splits at the recorded colon.
pub(in crate::document) struct Word {
    /// Borrowed for a keyword, so that reading one allocates nothing.
    text: Cow<'static, str>,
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
            text: Cow::Owned(word.to_owned()),
            form: WordForm::Bare,
        }
    }

    pub(super) fn prefixed(name: PrefixedName<'_>) -> Self {
        let form = WordForm::Prefixed(name.prefix().len());
        if name.is_namespace()
            && let Some(keyword) = keyword(name.prefix())
        {
            return Self {
                text: Cow::Borrowed(keyword),
                form,
            };
        }
        let mut text = String::with_capacity(name.prefix().len() + 1 + name.local().len());
        text.push_str(name.prefix());
        text.push(':');
        text.push_str(name.local());
        Self {
            text: Cow::Owned(text),
            form,
        }
    }

    pub(super) fn blank(label: &str) -> Self {
        Self {
            text: Cow::Owned(format!("_:{label}")),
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
        self.text.into_owned()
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
