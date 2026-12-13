// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A character that a line fold splits in two, read from a file's bytes: very simple writers fold
//! at 75 bytes in the middle of a UTF-8 sequence, and RFC 6350 §3.2 says a reader puts the
//! sequence back together.

use mailcraft_model::Contact;
use proptest::prelude::*;

use crate::{parse, parse_bytes};

/// The one contact of a file.
fn one(bytes: &[u8]) -> Contact {
    let mut got = parse_bytes(bytes);
    assert_eq!(got.len(), 1, "{}", String::from_utf8_lossy(bytes));
    got.remove(0)
}

#[test]
fn a_character_a_fold_splits_is_read_whole() {
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\n\
FN:Zo\xc3\r\n \xab Ng\r\n\
N;CHARSET=UTF-8:M\xc3\r\n \xbcller;J\xc3\xbcrgen;;;\r\n\
NOTE:\xe6\x9d\r\n \xb1\xe4\xba\xac\r\n\
item1.ORG:K\xc3\r\n \xb6ln GmbH\r\n\
TITLE:Caf\xc3\xa9 au lait, cr\xc3\r\n \xa8me br\xc3\xbbl\xc3\xa9e\r\n\
END:VCARD\r\n");
    assert_eq!((c.display_name.as_str(), c.last.as_str(), c.first.as_str()), ("Zoë Ng", "Müller", "Jürgen"));
    assert_eq!(c.notes, "東京");
    assert_eq!(c.company, "Köln GmbH");
    // The rest of the line isn't taken for Windows-1252 because one character on it was cut.
    assert_eq!(c.title, "Café au lait, crème brûlée");
    // A four-byte character cut after each of its first three bytes, folded with a space or a
    // tab, at a CRLF, a bare LF or a CR; vCard 4.0, and a card that names no version.
    for card in [
        &b"BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Party \xf0\r\n \x9f\x8e\x89 time\r\nEND:VCARD\r\n"[..],
        b"BEGIN:VCARD\nVERSION:3.0\nFN:Party \xf0\x9f\n\t\x8e\x89 time\nEND:VCARD\n",
        b"BEGIN:VCARD\rFN:Party \xf0\x9f\x8e\r \x89 time\rEND:VCARD\r",
        b"BEGIN:VCARD\r\nFN:Party \xf0\x9f\x8e\r\n \x89\r\n  time\r\nEND:VCARD",
    ] {
        assert_eq!(one(card).display_name, "Party 🎉 time", "{}", String::from_utf8_lossy(card));
    }
}

#[test]
fn a_charset_read_as_utf8_has_its_cut_character_read_whole() {
    // US-ASCII with 8-bit bytes is guessed as a value with no charset is, and so is a set that
    // raw 8-bit bytes can't be in; UTF-8 by another of its names, and a set the decoder doesn't
    // know, are read as UTF-8.
    for charset in ["US-ASCII", "UTF-16", "ISO-2022-JP", "unicode-1-1-utf-8", "x-unknown"] {
        let card = [&b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN;CHARSET="[..], charset.as_bytes(), b":Zo\xc3\r\n \xab Ng\r\nEND:VCARD\r\n"].concat();
        assert_eq!(one(&card).display_name, "Zoë Ng", "{charset}");
    }
    // Guessed, a line that isn't UTF-8 anyway stays Windows-1252.
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nNOTE;CHARSET=us-ascii:Zo\xeb caf\xc3\r\n \xa9\r\nEND:VCARD\r\n");
    assert_eq!(c.notes, "Zoë cafÃ©");
}

#[test]
fn what_no_split_character_explains_is_read_as_before() {
    // vCard 2.1 folds where there is white space, and keeps it: bytes in Windows-1252 that would
    // make a UTF-8 character across such a fold stay as they are.
    let c = one(b"BEGIN:VCARD\r\nVERSION:2.1\r\nNOTE:CAF\xc9\r\n \x96 BAR\r\nEND:VCARD\r\n");
    assert_eq!(c.notes, "CAFÉ – BAR");
    // A charset of its own, where the same bytes mean two letters.
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nNOTE;CHARSET=windows-1250:IVI\xc6\r\n \x8aIMUN\r\nEND:VCARD\r\n");
    assert_eq!(c.notes, "IVIĆŠIMUN");
    // Without a charset, a line that isn't UTF-8 anyway is Windows-1252 as before, and so is a
    // line whose last byte would only make a character with the start of a line that isn't.
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nNOTE:Zo\xeb caf\xc3\r\n \xa9\r\nEND:VCARD\r\n");
    assert_eq!(c.notes, "Zoë cafÃ©");
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nNOTE:CAF\xc9\r\n \x96BAR \xe9t\xe9\r\nEND:VCARD\r\n");
    assert_eq!(c.notes, "CAFÉ–BAR été");
    // A first byte the next line doesn't finish, or no next line that goes on with it.
    assert_eq!(one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Zo\xc3\r\n Ng\r\nEND:VCARD\r\n").display_name, "ZoÃNg");
    assert_eq!(one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN;CHARSET=UTF-8:Zo\xc3\r\n Ng\r\nEND:VCARD\r\n").display_name, "Zo\u{fffd}Ng");
    let c = one(b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Zo\xc3\r\nNOTE:\xab\r\nEND:VCARD\r\n");
    assert_eq!((c.display_name.as_str(), c.notes.as_str()), ("ZoÃ", "«"));
    // Quoted-printable soft line breaks are untouched.
    let c = one(b"BEGIN:VCARD\r\nVERSION:2.1\r\nFN:Zo\xc3\xab\r\nNOTE;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=\r\n=BCller\r\nEND:VCARD\r\n");
    assert_eq!((c.display_name.as_str(), c.notes.as_str()), ("Zoë", "Müller"));
}

#[test]
fn each_card_is_read_in_its_own_version() {
    // A 2.1 card with a card in it (an AGENT) that names no version, and one more card after it
    // that names none: the 2.1 card's fold keeps its white space after the card in it is over,
    // and the folds of the other two cut characters.
    let got = parse_bytes(
        b"BEGIN:VCARD\r\nVERSION:2.1\r\nFN:Ada\r\nAGENT:\r\nBEGIN:VCARD\r\nFN:Zo\xc3\r\n \xab\r\nEND:VCARD\r\n\
NOTE:CAF\xc9\r\n \x96 BAR\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nFN:Bj\xc3\r\n \xb6rk\r\nEND:VCARD\r\n",
    );
    let read: Vec<(&str, &str)> = got.iter().map(|c| (c.display_name.as_str(), c.notes.as_str())).collect();
    assert_eq!(read, [("Ada", "CAFÉ – BAR"), ("Zoë", ""), ("Björk", "")]);
}

proptest! {
    #[test]
    fn a_value_folded_at_any_byte_reads_as_it_does_unfolded(
        text in "(\\PC|[aé東🎉 ]){0,100}",
        width in 4usize..80,
        version in prop::sample::select(vec!["3.0", "4.0"]),
    ) {
        // Folded by counting bytes, wherever the characters are.
        let line = format!("NOTE:{text}");
        let mut folded = Vec::new();
        for (i, piece) in line.as_bytes().chunks(width).enumerate() {
            if i > 0 {
                folded.extend_from_slice(b"\r\n ");
            }
            folded.extend_from_slice(piece);
        }
        let card = |note: &[u8]| [format!("BEGIN:VCARD\r\nVERSION:{version}\r\nFN:x\r\n").as_bytes(), note, b"\r\nEND:VCARD\r\n"].concat();
        let unfolded = String::from_utf8(card(line.as_bytes())).unwrap();
        prop_assert_eq!(parse_bytes(&card(&folded)), parse(&unfolded));
    }
}
