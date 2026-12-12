// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A link on a picture in the plain-text part: its address after the picture's description, as a
//! text link's goes after its text.

use super::*;

const STUDIO: &str = "https://lumen.example/studio";

fn linked(url: &str) -> Style {
    Style { link: Some(url.into()), ..Style::default() }
}

/// `See `, picture 1 in `style`, ` here`.
fn text_with_picture(style: Style) -> RichText {
    RichText::from_paragraphs(vec![Paragraph::new(vec![Run::plain("See "), Run::picture(1, style), Run::plain(" here")], ListKind::None)])
}

fn logo(id: u32) -> Option<String> {
    (id == 1).then(|| "Lumen Studio logo".to_string())
}

#[test]
fn a_linked_picture_s_address_follows_its_description_in_plain_text() {
    assert_eq!(text_with_picture(linked(STUDIO)).to_plain_with(logo), format!("See [Lumen Studio logo] <{STUDIO}> here"));
    // Without a link, as before.
    assert_eq!(text_with_picture(Style::default()).to_plain_with(logo), "See [Lumen Studio logo] here");
}

#[test]
fn a_picture_s_address_is_written_only_after_its_description_and_only_where_the_html_has_it() {
    let text = text_with_picture(linked(STUDIO));
    // A picture left out leaves no address behind.
    assert_eq!(text.to_plain_with(|_| None), "See  here");
    assert_eq!(text.to_plain(), "See  here");
    // A description that already says the address is not followed by it again.
    assert_eq!(text.to_plain_with(|_| Some("lumen.example/studio".into())), "See [lumen.example/studio] here");
    // An address the HTML part doesn't write (a quoted original's `cid:` link) isn't written here.
    assert_eq!(text_with_picture(linked("cid:logo@lumen.example")).to_plain_with(logo), "See [Lumen Studio logo] here");
}
