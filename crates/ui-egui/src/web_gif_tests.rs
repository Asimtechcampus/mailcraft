// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The GIF the emoji panel puts on the clipboard by its web address (`web_gif`).

use super::{file_name, from_clipboard, gif_address};
use crate::RichClipboard;

/// What Windows' emoji panel puts on the clipboard: the GIF's address and nothing else.
const PANEL: &str = r#"<!DOCTYPE><HTML><BODY><!--StartFragment --><img src="https://media2.giphy.com/media/v1.Y2lk/TJaB1LL040UeY/giphy.gif?cid=abc&ep=v1"><!--EndFragment --></BODY></HTML>"#;

#[test]
fn the_emoji_panels_html_is_a_gif_address() {
    assert_eq!(gif_address(PANEL).as_deref(), Some("https://media2.giphy.com/media/v1.Y2lk/TJaB1LL040UeY/giphy.gif?cid=abc&ep=v1"));
    // The scheme is written small, the rest as it is; an address written in HTML is read as a browser does.
    assert_eq!(gif_address(r#"<img src="HTTPS://cdn.example/a/B.GIF">"#).as_deref(), Some("https://cdn.example/a/B.GIF"));
    assert_eq!(gif_address(r#"<img src="https://cdn.example/a.gif?x=1&amp;y=2">"#).as_deref(), Some("https://cdn.example/a.gif?x=1&y=2"));
    // A character that is more than one byte at the place the scheme is cut is no scheme, and no panic.
    for html in [r#"<img src="https:/é/a.gif">"#, r#"<img src="é">"#, r#"<img src="">"#, r#"<img src="https://">"#] {
        assert_eq!(gif_address(html), None, "{html}");
    }
}

#[test]
fn nothing_but_one_secure_gif_alone_is_taken() {
    for html in [
        // Not a GIF, not secure, no host, a user name in it, not an address at all.
        r#"<img src="https://pics.example/cat.png">"#,
        r#"<img src="http://pics.example/a.gif">"#,
        r#"<img src="https:///a.gif">"#,
        r#"<img src="https://user:pw@pics.example/a.gif">"#,
        r#"<img src="cid:a.gif">"#,
        r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=">"#,
        r#"<img src="https://pics.example/a.gif.exe">"#,
        r#"<img src="https://pics.example.gif">"#,
        // Words, a table, a rule or a second picture beside it are the HTML's.
        r#"<p>Look: <img src="https://pics.example/a.gif"></p>"#,
        r#"<img src="https://pics.example/a.gif"><table><tr><td>Jane Doe</td></tr></table>"#,
        r#"<img src="https://pics.example/a.gif"><hr>"#,
        r#"<img src="https://pics.example/a.gif"><img src="https://pics.example/b.gif">"#,
        "",
        "plain text",
    ] {
        assert_eq!(gif_address(html), None, "{html}");
    }
}

#[test]
fn a_gif_is_put_in_the_message_under_the_last_part_of_its_address() {
    assert_eq!(file_name("https://media2.giphy.com/media/x/giphy.gif?cid=abc"), "giphy.gif");
    assert_eq!(file_name("https://pics.example/a/b.gif#frag"), "b.gif");
    assert_eq!(file_name("https://pics.example/"), "picture.gif");
}

/// A clipboard with HTML, and a web that has `served` at the one address.
struct Board {
    html: Option<String>,
    served: Option<Vec<u8>>,
    asked: std::cell::RefCell<Vec<String>>,
}

impl RichClipboard for Board {
    fn put(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn html(&self) -> Option<String> {
        self.html.clone()
    }
    fn download_picture(&self, url: &str) -> Option<Vec<u8>> {
        self.asked.borrow_mut().push(url.to_string());
        self.served.clone()
    }
}

fn board(html: Option<&str>, served: Option<Vec<u8>>) -> Board {
    Board { html: html.map(String::from), served, asked: Default::default() }
}

#[test]
fn what_was_downloaded_is_a_gif_or_the_still_picture_stays() {
    let gif = b"GIF89a\x01\x00\x01\x00".to_vec();
    let b = board(Some(PANEL), Some(gif.clone()));
    assert_eq!(from_clipboard(&b), Some(("giphy.gif".to_string(), gif.clone())));
    assert_eq!(b.asked.borrow().len(), 1, "one download");
    assert_eq!(from_clipboard(&board(Some(PANEL), Some(b"GIF87a..".to_vec()))).map(|(_, b)| b.len()), Some(8));
    // Not a GIF whatever the address says, nothing came, or too large: not taken.
    assert_eq!(from_clipboard(&board(Some(PANEL), Some(b"<html>not found</html>".to_vec()))), None);
    assert_eq!(from_clipboard(&board(Some(PANEL), Some(b"\x89PNG\r\n\x1a\n".to_vec()))), None);
    assert_eq!(from_clipboard(&board(Some(PANEL), None)), None);
    let mut big = b"GIF89a".to_vec();
    big.resize(mailcraft_model::pictures::MAX_PICTURE_BYTES + 1, 0);
    assert_eq!(from_clipboard(&board(Some(PANEL), Some(big))), None);
}

#[test]
fn a_paste_that_has_read_the_html_does_not_read_it_again() {
    struct Once(std::cell::Cell<u32>);
    impl RichClipboard for Once {
        fn put(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn html(&self) -> Option<String> {
            self.0.set(self.0.get() + 1);
            (self.0.get() == 1).then(|| PANEL.to_string())
        }
        fn download_picture(&self, _: &str) -> Option<Vec<u8>> {
            Some(b"GIF89a".to_vec())
        }
    }
    let board = Once(Default::default());
    let html = board.html().unwrap();
    assert_eq!(super::from_html(&board, &html).map(|(name, _)| name).as_deref(), Some("giphy.gif"));
    assert_eq!(board.0.get(), 1, "from_html asked the clipboard again");
    // The one that has not read it reads it once, and this one can't be read twice.
    assert_eq!(from_clipboard(&board), None);
}

#[test]
fn nothing_is_downloaded_unless_the_html_is_a_gif_alone() {
    for html in [None, Some("<p>text</p>"), Some(r#"<img src="https://pics.example/cat.png">"#)] {
        let b = board(html, Some(b"GIF89a".to_vec()));
        assert_eq!(from_clipboard(&b), None);
        assert!(b.asked.borrow().is_empty(), "{html:?} asked the web");
    }
}
