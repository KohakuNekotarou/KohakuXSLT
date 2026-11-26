//! Character expansion (Serialization 3.1 section 4, rules c and d): the characters a character map replaces, and
//! Unicode normalization of the others - a character the map replaced is not normalized, so the text is cut at
//! those characters and each run between them normalized by itself.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::unicode::{Form, normalize};

/// A part of a text node or attribute value as the writers write it.
pub(crate) enum Piece<'t> {
    /// Characters the map did not replace, normalized when a form is asked for.
    Text(Cow<'t, str>),
    /// What the character map writes for one character.
    Mapped(&'t str),
}

/// text cut at the characters maps replaces (when apply_maps), the runs between them in form (when there is one).
pub(crate) fn expand<'t>(text: &'t str, maps: &'t HashMap<char, String>, apply_maps: bool, form: Option<Form>) -> Vec<Piece<'t>> {
    let normal = |run: &'t str| match form {
        Some(f) => Cow::Owned(normalize(run, f)),
        None => Cow::Borrowed(run),
    };
    let mut out = Vec::new();
    let mut start = 0;
    if apply_maps && !maps.is_empty() {
        for (i, c) in text.char_indices() {
            if let Some(replacement) = maps.get(&c) {
                if start < i {
                    out.push(Piece::Text(normal(&text[start..i])));
                }
                out.push(Piece::Mapped(replacement));
                start = i + c.len_utf8();
            }
        }
    }
    if start < text.len() {
        out.push(Piece::Text(normal(&text[start..])));
    }
    out
}
