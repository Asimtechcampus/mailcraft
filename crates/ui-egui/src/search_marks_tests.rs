// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The words of the search in view are tinted in the list and in the message being read (#2086).

use egui::Shape;
use egui::text::{LayoutJob, TextFormat};
use serde_json::json;

use crate::people_view::testing::{self, Window};
use crate::search_marks::{Found, tint};
use crate::theme::Tokens;

const BODY: u8 = mailcraft_model::words::BODY;
const SUBJECT: u8 = mailcraft_model::words::SUBJECT;

#[test]
fn the_words_are_found_whatever_their_case_and_accents_in_bytes_and_in_characters() {
    let found = Found::of("cafe \"next week\"", BODY);
    let text = "Café? See you NEXT week at the café.";
    let bytes: Vec<&str> = found.in_text(text).into_iter().map(|r| &text[r]).collect();
    assert_eq!(bytes, ["Café", "NEXT week", "café"]);
    let chars: Vec<String> = found
        .in_texts(std::iter::once((0, String::new(), text)))
        .remove(&0)
        .unwrap_or_default()
        .into_iter()
        .map(|r| text.chars().skip(r.start).take(r.len()).collect())
        .collect();
    assert_eq!(chars, ["Café", "NEXT week", "café"], "counted in characters: é is two bytes");
}

#[test]
fn only_the_words_that_look_in_a_part_are_tinted_there() {
    assert!(Found::of("subject:budget", BODY).is_empty());
    assert!(!Found::of("subject:budget", SUBJECT).is_empty());
    assert!(Found::of("is:unread has:attachment -draft from:ada@example.org", BODY).is_empty());
    assert!(Found::of("", SUBJECT).is_empty());
}

#[test]
fn a_phrase_a_paragraph_s_end_splits_is_tinted_in_both() {
    let found = Found::of("body:\"budget review\"", BODY);
    let marks = found.in_texts(
        [(3, "", "The budget"), (7, "\n\n", "review is Thursday"), (9, "\n\n", "Nothing here")].into_iter().map(|(k, b, t)| (k, b.to_string(), t)),
    );
    let at = |key| marks.get(&key).map(|v| v.iter().map(|r| (r.start, r.end)).collect::<Vec<_>>());
    assert_eq!(at(3), Some(vec![(4, 10)]));
    assert_eq!(at(7), Some(vec![(0, 6)]));
    assert!(!marks.contains_key(&9), "a text with nothing found is left out");
}

#[test]
fn a_word_a_long_paragraph_was_cut_inside_stays_one_word() {
    // "budgetreview" cut in two with nothing between: not the phrase "budget review".
    let found = Found::of("body:\"budget review\"", BODY);
    let cut = [(0, "", "x budget"), (1, "", "review y")].into_iter().map(|(k, b, t)| (k, b.to_string(), t));
    assert!(found.in_texts(cut).is_empty());
}

#[test]
fn a_subject_in_a_cell_is_searched_alone() {
    // A draft's subject "budget", in a cell that says "[Draft] budget": the phrase "draft budget"
    // would run into the label, and must not take the subject's own word with it.
    let found = Found::of("budget \"draft budget\"", SUBJECT);
    assert_eq!(found.in_part("[Draft] budget", 8..14).into_iter().map(|r| (r.start, r.end)).collect::<Vec<_>>(), [(8, 14)]);
    assert!(found.in_part("[Draft] budget", 8..99).is_empty(), "a part past the end finds nothing");
}

#[test]
fn runs_that_overlap_are_tinted_once() {
    let found = Found::of("budget \"budget review\"", BODY);
    let text = "The budget review";
    assert_eq!(found.in_text(text), vec![4..17]);
}

#[test]
fn tinting_splits_the_sections_and_changes_nothing_else() {
    let plain = TextFormat { color: egui::Color32::RED, ..Default::default() };
    let bold = TextFormat { color: egui::Color32::BLUE, ..Default::default() };
    let mut job = LayoutJob::default();
    job.append("Hello brave ", 2.0, plain.clone());
    job.append("new world", 0.0, bold.clone());
    let before = job.clone();
    // A mark across the two sections, and one inside the second.
    tint(&mut job, &[6..15, 16..21], egui::Color32::YELLOW);
    assert_eq!(job.text, before.text);
    let parts: Vec<(&str, bool, egui::Color32)> = job
        .sections
        .iter()
        .map(|s| (&job.text[s.byte_range.start.0..s.byte_range.end.0], s.format.background == egui::Color32::YELLOW, s.format.color))
        .collect();
    assert_eq!(
        parts,
        [
            ("Hello ", false, egui::Color32::RED),
            ("brave ", true, egui::Color32::RED),
            ("new", true, egui::Color32::BLUE),
            (" ", false, egui::Color32::BLUE),
            ("world", true, egui::Color32::BLUE),
        ]
    );
    assert_eq!(job.sections[0].leading_space, 2.0, "the first section keeps its lead, and no other gains one");
    assert!(job.sections[1..].iter().all(|s| s.leading_space == 0.0));
    let mut untouched = before.clone();
    tint(&mut untouched, &[], egui::Color32::YELLOW);
    assert_eq!(untouched, before);
}

fn window() -> Window {
    let mut w = testing::window("view.mail");
    let _ = w.state_mut().execute("ui.dismissReminder", json!({"all": true}));
    w.run_steps(2);
    w
}

/// Everything the last frame painted, one shape after another.
fn painted(w: &Window) -> Vec<Shape> {
    fn add(shape: &Shape, out: &mut Vec<Shape>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|s| add(s, out)),
            other => out.push(other.clone()),
        }
    }
    let mut out = Vec::new();
    w.output().shapes.iter().for_each(|s| add(&s.shape, &mut out));
    out
}

/// Which of a row's lines a painted text is: the preview is laid out with its own line pitch, a
/// subject (and every other one-line text) without one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Any,
    Subject,
    Preview,
}

/// The texts painted with the search's tint behind them, in text painted as one piece (the list's
/// rows), of the lines `line` says.
fn tinted(w: &Window, line: Line) -> Vec<String> {
    let fill = Tokens::get(&w.ctx).find_highlight;
    painted(w)
        .into_iter()
        .filter_map(|s| if let Shape::Text(t) = s { Some(t.galley) } else { None })
        .filter(|g| {
            let preview = g.job.sections.iter().any(|s| s.format.line_height.is_some());
            match line {
                Line::Any => true,
                Line::Subject => !preview,
                Line::Preview => preview,
            }
        })
        .flat_map(|g| {
            let job = g.job.clone();
            job.sections
                .iter()
                .filter(|s| s.format.background == fill)
                .map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn tinted_texts(w: &Window) -> Vec<String> {
    tinted(w, Line::Any)
}

/// How many rectangles were painted in the search's tint (the reading pane's).
fn tinted_rects(w: &Window) -> usize {
    let fill = Tokens::get(&w.ctx).find_highlight;
    painted(w).into_iter().filter(|s| matches!(s, Shape::Rect(r) if r.fill == fill && r.rect.width() > 0.1)).count()
}

fn search(w: &mut Window, query: &str) {
    w.state_mut().execute("view.search", json!({"query": query, "scope": "everywhere"})).unwrap();
    w.run_steps(3);
}

#[test]
fn a_search_tints_its_words_in_the_rows_it_lists() {
    let mut w = window();
    assert!(tinted_texts(&w).is_empty(), "nothing is tinted without a search");
    search(&mut w, "atlas");
    let tinted = tinted_texts(&w);
    assert!(!tinted.is_empty(), "the rows show where atlas is");
    assert!(tinted.iter().all(|t| mailcraft_model::words::fold(t).starts_with("atlas")), "{tinted:?}");
    search(&mut w, "");
    assert!(tinted_texts(&w).is_empty(), "clearing the search clears the tint");
}

#[test]
fn the_message_opened_from_a_search_has_its_words_tinted() {
    let mut w = window();
    search(&mut w, "atlas");
    let found = w.state_mut().session.rows();
    let first = found.iter().find(|r| {
        w.state()
            .session
            .mailbox
            .message(r.id)
            .is_some_and(|m| mailcraft_model::words::starts_in(&m.body.text, &mailcraft_model::words::words("atlas")))
    });
    let id = first.expect("a message whose text has atlas").id;
    w.state_mut().execute("mail.select", json!({"id": id})).unwrap();
    w.run_steps(6);
    assert!(tinted_rects(&w) > 0, "the body shows where atlas is");
    search(&mut w, "");
    w.run_steps(2);
    assert_eq!(tinted_rects(&w), 0);
}

#[test]
fn a_subject_word_is_tinted_in_subjects_and_a_body_word_in_previews() {
    let mut w = window();
    search(&mut w, "subject:atlas");
    let subjects = tinted(&w, Line::Subject);
    assert!(!subjects.is_empty() && subjects.iter().all(|t| mailcraft_model::words::fold(t) == "atlas"), "{subjects:?}");
    assert!(tinted(&w, Line::Preview).is_empty(), "subject: looks in the subject alone");
    search(&mut w, "body:atlas");
    assert!(!tinted(&w, Line::Preview).is_empty(), "the preview shows where atlas is in the text");
    assert!(tinted(&w, Line::Subject).is_empty(), "body: looks in the text alone");
}

#[test]
fn the_window_s_no_subject_is_not_tinted() {
    let mut w = window();
    let id = w.state_mut().session.rows().first().unwrap().id;
    if let Ok(m) = w.state_mut().session.mailbox.message_mut(id) {
        m.subject.clear();
        m.body.text = "No news, no subject here.".into();
    }
    search(&mut w, "no subject");
    let fill = Tokens::get(&w.ctx).find_highlight;
    let placeholder = crate::tl!("(no subject)");
    let galleys: Vec<_> = painted(&w)
        .into_iter()
        .filter_map(|s| if let Shape::Text(t) = s { Some(t.galley) } else { None })
        .filter(|g| g.job.text == placeholder)
        .collect();
    assert!(!galleys.is_empty(), "the message is listed, with the window's words for its subject");
    assert!(galleys.iter().all(|g| g.job.sections.iter().all(|s| s.format.background != fill)), "they aren't the message's: not tinted");
}

#[test]
fn the_list_in_columns_tints_the_subject_too() {
    let mut w = window();
    w.state_mut().execute("view.readingPane", json!({"value": "off"})).unwrap();
    w.state_mut().execute("view.columns", json!({"enabled": true})).unwrap();
    w.run_steps(3);
    search(&mut w, "subject:atlas");
    let subject_column = mailcraft_engine::columns::Column::Subject as u64;
    assert!(w.state().hit.rect("columnHeader", subject_column).is_some(), "the list is in columns");
    let subjects = tinted(&w, Line::Subject);
    assert!(!subjects.is_empty() && subjects.iter().all(|t| mailcraft_model::words::fold(t) == "atlas"), "{subjects:?}");
}
