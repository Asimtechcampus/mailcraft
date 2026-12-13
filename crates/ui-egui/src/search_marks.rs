// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The words of the search in view, tinted where the list and the reading pane show them, so the
//! owner sees at once why a message matched and where in it the words are (#2086).

use std::ops::Range;
use std::sync::Arc;

use egui::Color32;
use egui::text::{ByteIndex, LayoutJob, LayoutSection};
use mailcraft_model::search::Query;
use mailcraft_model::words;

/// What the search in view looks for in one part of a message (a bit of [`words`]: the subject,
/// the body): each run of words it must find there, folded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    runs: Vec<Vec<String>>,
}

impl Found {
    /// The runs of words `search` looks for in `field` ([`Query::found_words`]).
    pub(crate) fn of(search: &str, field: u8) -> Found {
        let query = Query::parse(search);
        Found { runs: query.found_words(field).into_iter().map(<[String]>::to_vec).collect() }
    }

    /// [`Found::of`], parsed once for as long as the search stays the same, not for every row in
    /// every frame.
    pub(crate) fn kept(ctx: &egui::Context, search: &str, field: u8) -> Arc<Found> {
        let slot = egui::Id::unique(("search_marks", field));
        if let Some((kept, found)) = ctx.data(|d| d.get_temp::<(String, Arc<Found>)>(slot))
            && kept == search
        {
            return found;
        }
        let found = Arc::new(Found::of(search, field));
        ctx.data_mut(|d| d.insert_temp(slot, (search.to_string(), found.clone())));
        found
    }

    /// What the search in view of `app` looks for in `field`; none while no search is in view, or
    /// when it looks for no words there (`is:unread`, `subject:` for the body).
    pub(crate) fn in_view(app: &crate::MailApp, ctx: &egui::Context, field: u8) -> Option<Arc<Found>> {
        let search = &app.session.view.search;
        (!search.trim().is_empty()).then(|| Found::kept(ctx, search, field)).filter(|f| !f.is_empty())
    }

    /// [`Found::in_text`], but only what lies wholly within `part` of `text`: the subject's words
    /// in a cell that writes more around it (`[Draft]`, a count).
    pub(crate) fn in_part(&self, text: &str, part: Range<usize>) -> Vec<Range<usize>> {
        self.in_text(text).into_iter().filter(|r| part.start <= r.start && r.end <= part.end).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Where in `text` they are, in bytes: in order, never overlapping, at most
    /// [`words::MAX_FOUND`].
    pub(crate) fn in_text(&self, text: &str) -> Vec<Range<usize>> {
        let mut all: Vec<Range<usize>> = self.runs.iter().flat_map(|run| words::found_in(text, run)).collect();
        all.sort_by_key(|r| (r.start, r.end));
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(all.len());
        for r in all {
            match merged.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => merged.push(r),
            }
        }
        merged.truncate(words::MAX_FOUND);
        merged
    }

    /// [`Found::in_text`], counted in characters rather than bytes: where a laid-out text's glyphs
    /// are.
    pub(crate) fn chars_in(&self, text: &str) -> Vec<Range<usize>> {
        let ranges = self.in_text(text);
        if ranges.is_empty() {
            return ranges;
        }
        // Each byte offset the ranges name, as a character index (one pass over the text).
        let mut out = Vec::with_capacity(ranges.len());
        let mut chars = 0usize;
        let mut bytes = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).peekable();
        let mut at = |offset: usize| {
            while bytes.next_if(|b| *b < offset).is_some() {
                chars += 1;
            }
            chars
        };
        for r in ranges {
            let start = at(r.start);
            let end = at(r.end);
            out.push(start..end);
        }
        out
    }
}

/// `job` with `fill` behind the bytes `marks` names ([`Found::in_text`] of its text): its sections
/// split where a mark begins or ends, nothing else changed, so it lays out as it did.
pub(crate) fn tint(job: &mut LayoutJob, marks: &[Range<usize>], fill: Color32) {
    if marks.is_empty() {
        return;
    }
    let mut out: Vec<LayoutSection> = Vec::with_capacity(job.sections.len().saturating_add(marks.len().saturating_mul(2)));
    for section in job.sections.drain(..) {
        let end = section.byte_range.end.0;
        let mut at = section.byte_range.start.0;
        let mut lead = section.leading_space;
        for mark in marks {
            let (lo, hi) = (mark.start.max(at), mark.end.min(end));
            if lo >= hi {
                continue;
            }
            if lo > at {
                out.push(LayoutSection { leading_space: lead, byte_range: ByteIndex(at)..ByteIndex(lo), format: section.format.clone() });
                lead = 0.0;
            }
            let mut format = section.format.clone();
            format.background = fill;
            out.push(LayoutSection { leading_space: lead, byte_range: ByteIndex(lo)..ByteIndex(hi), format });
            lead = 0.0;
            at = hi;
        }
        if at < end || out.last().is_none_or(|last| last.byte_range.end.0 < end) {
            out.push(LayoutSection { leading_space: lead, byte_range: ByteIndex(at)..ByteIndex(end), format: section.format });
        }
    }
    job.sections = out;
}
