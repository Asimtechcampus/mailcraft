// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A GIF picked in Windows' emoji panel (Win + .) and pasted into a message being written.
//!
//! The panel puts two things on the clipboard: one still frame as a bitmap, and HTML that is that
//! GIF's web address alone (`<img src="https://media.giphy.com/…/giphy.gif">`). The window layer
//! hands over only the bitmap, so the GIF arrived as a still `picture.png`. Outlook keeps the
//! address and sends the real GIF; this does the same: when the clipboard's HTML is one picture
//! and its address is a GIF on the web, the GIF is downloaded (by the host, with the limits of
//! every picture taken from the web: `RichClipboard::download_picture`) and put in the message as
//! it is, so that it still moves. Anything else about the clipboard is as it was.

use crate::RichClipboard;

/// The most bytes of a GIF taken (the most a picture in a message may have).
const MAX_BYTES: usize = mailcraft_model::pictures::MAX_PICTURE_BYTES;

/// The address of the GIF the clipboard's HTML is, when it is that picture alone and the address
/// is a secure web address whose path ends in `.gif`.
pub fn gif_address(html: &str) -> Option<String> {
    use mailcraft_html::BlockKind;
    let blocks = mailcraft_html::parse_text(html);
    let mut pictures = blocks.iter().filter_map(|b| match &b.kind {
        BlockKind::Image { src, .. } => Some(src.as_str()),
        _ => None,
    });
    let src = pictures.next()?;
    let alone = pictures.next().is_none()
        && blocks.iter().all(|b| match b.kind {
            BlockKind::Image { .. } => true,
            BlockKind::Table(_) | BlockKind::Rule => false,
            _ => b.text().trim().is_empty(),
        });
    let src = src.trim();
    // Cut at character boundaries only: what is on the clipboard is hostile.
    let (scheme, rest) = (src.get(..8)?, src.get(8..)?);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = path.split_once('/')?;
    (alone && scheme.eq_ignore_ascii_case("https://") && !host.is_empty() && !host.contains('@') && path.to_ascii_lowercase().ends_with(".gif"))
        .then(|| format!("https://{rest}"))
}

/// The name a GIF at `address` is put in the message under: the last part of its path.
fn file_name(address: &str) -> String {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    if name.is_empty() { "picture.gif".to_string() } else { name.to_string() }
}

/// The GIF the clipboard's `html` is, with its name, when the host could download it: what it
/// downloaded is checked to be a GIF by its own bytes. The HTML is the one the paste already read:
/// the emoji panel's can't always be read a second time.
pub fn from_html(board: &dyn RichClipboard, html: &str) -> Option<(String, Vec<u8>)> {
    let address = gif_address(html)?;
    let bytes = board.download_picture(&address)?;
    let is_gif = bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a");
    (is_gif && bytes.len() <= MAX_BYTES).then(|| (file_name(&address), bytes))
}

/// [`from_html`] for the clipboard's own HTML, for a paste that has not read it yet.
pub fn from_clipboard(board: &dyn RichClipboard) -> Option<(String, Vec<u8>)> {
    from_html(board, &board.html()?)
}

#[cfg(test)]
#[path = "web_gif_tests.rs"]
mod web_gif_tests;
