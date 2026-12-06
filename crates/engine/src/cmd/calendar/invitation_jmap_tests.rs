// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Invitations to a JMAP account whose calendars are read (#1072): answered by mail, the meeting
//! shown from its calendar left as the server has it, and the answer given here the one said.

use mailcraft_model::remote::EventsDownload;
use mailcraft_model::sync::JmapMailResult;
use mailcraft_model::{Id, Response};
use serde_json::{Value, json};

use super::tests::{clock, mail, now, outbox, run, serve, theirs};
use crate::Session;
use crate::cmd::remote;

/// A JMAP account, `ada@example.org`, whose one calendar was read (#1072).
fn jmap_with_calendar(s: &mut Session) -> Id {
    let server = mailcraft_model::JmapServer { session: "https://jmap.example/.well-known/jmap".into(), bearer: true };
    let jmap = mailcraft_model::Account {
        name: "Ada".into(),
        email: "ada@example.org".into(),
        kind: mailcraft_model::AccountKind::Jmap,
        jmap: Some(server),
        ..Default::default()
    };
    let account = s.mailbox.add_account(jmap);
    let list = mailcraft_model::remote::CalendarsDownload {
        account,
        email: "ada@example.org".into(),
        complete: true,
        calendars: vec![mailcraft_model::remote::RemoteCalendar {
            id: "K1".into(),
            name: "Work".into(),
            rights: mailcraft_model::Rights::Read,
            main: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    remote::apply_calendars(s, &list).unwrap();
    account
}

/// A JMAP account whose calendars are read (#1072) still answers by mail: a meeting that isn't on
/// its calendar yet is answered as before its calendars were read, and one shown from there is
/// answered without being changed, as the server has it.
#[test]
fn a_jmap_account_whose_calendars_are_read_answers_by_mail() {
    let mut s = Session::at(crate::sample::mailbox(now(), 0), now(), 0);
    let account = jmap_with_calendar(&mut s);
    serve(&mut s, account, vec![theirs("V1", "uid-shown", clock(15, 14, 0))]);
    let shown = s.mailbox.events.values().find(|e| e.uid == "uid-shown").map(|e| (**e).clone()).unwrap();
    assert!(remote::keeper(&s.mailbox, &shown.origin).is_some(), "on the JMAP account's calendar");

    // Not on its calendar yet: answered by mail, the meeting put here, as before.
    let request = mail(&mut s, account, "REQUEST", "uid-new", "");
    let said = run(&mut s, "calendar.invitation", json!({"message": request}));
    assert_eq!((said["answerable"].as_bool(), said["canSend"].as_bool(), said["served"].as_bool()), (Some(true), Some(true), Some(false)));
    let events = s.mailbox.events.len();
    let answered = run(&mut s, "calendar.respond", json!({"message": request, "response": "accept", "send": true}));
    assert_eq!((answered["onServer"].as_bool(), s.mailbox.events.len()), (Some(false), events + 1), "{answered}");
    let waiting = outbox(&s, account);
    assert!(matches!(waiting.as_slice(), [(subject, part)] if subject.starts_with("Accepted:") && part.contains("METHOD:REPLY")), "{waiting:?}");

    // Shown from its calendar: answered by mail, the meeting left as the server has it.
    let request = mail(&mut s, account, "REQUEST", "uid-shown", "");
    let said = run(&mut s, "calendar.invitation", json!({"message": request}));
    assert_eq!((said["answerable"].as_bool(), said["blocked"].clone(), said["canSend"].as_bool()), (Some(true), Value::Null, Some(true)));
    assert_eq!((said["event"].as_u64(), said["onServer"].as_bool()), (Some(shown.id), Some(false)));
    let events = s.mailbox.events.len();
    let answered = run(&mut s, "calendar.respond", json!({"message": request, "response": "tentative", "send": true}));
    assert_eq!((answered["event"].as_u64(), answered["onServer"].as_bool()), (Some(shown.id), Some(false)), "{answered}");
    assert_eq!(s.mailbox.events.len(), events, "not put a second time beside it");
    assert_eq!(s.mailbox.event(shown.id), Some(&shown), "not changed");
    let waiting = outbox(&s, account);
    assert!(waiting.iter().any(|(subject, part)| subject.starts_with("Tentative:") && part.contains("METHOD:REPLY")), "{waiting:?}");
    // Declined: the answer goes, and the meeting is not taken off a calendar that is only read.
    let request = mail(&mut s, account, "REQUEST", "uid-shown", "SEQUENCE:1\r\n");
    run(&mut s, "calendar.respond", json!({"message": request, "response": "decline", "send": true}));
    assert_eq!(s.mailbox.event(shown.id), Some(&shown));
    assert_eq!(outbox(&s, account).len(), 3);
}

/// A JMAP calendar shows a series as its occurrences, each an event of its own with the series'
/// `UID` and no rule (#1072). An invitation to one of them is about the one it names, by its
/// time or else its day, and answering it puts no second meeting beside it.
#[test]
fn an_invitation_to_one_occurrence_a_jmap_calendar_shows_is_about_that_occurrence() {
    let mut s = Session::at(crate::sample::mailbox(now(), 0), now(), 0);
    let account = jmap_with_calendar(&mut s);
    serve(&mut s, account, vec![theirs("V1", "uid-weekly", clock(15, 14, 0)), theirs("V2", "uid-weekly", clock(22, 14, 0))]);
    let shown = |s: &Session, id: &str| s.mailbox.events.values().find(|e| e.origin.id == id).map(|e| (**e).clone()).unwrap();
    let (first, second) = (shown(&s, "V1"), shown(&s, "V2"));

    // By its time: the 22nd.
    let one = "RECURRENCE-ID:20261022T140000Z\r\nDTSTART:20261022T140000Z\r\nDTEND:20261022T150000Z\r\n";
    let request = mail(&mut s, account, "REQUEST", "uid-weekly", one);
    let said = run(&mut s, "calendar.invitation", json!({"message": request}));
    assert_eq!((said["event"].as_u64(), said["answerable"].as_bool(), said["blocked"].clone()), (Some(second.id), Some(true), Value::Null));
    let events = s.mailbox.events.len();
    let answered = run(&mut s, "calendar.respond", json!({"message": request, "response": "accept", "send": true}));
    assert_eq!((answered["event"].as_u64(), answered["onServer"].as_bool()), (Some(second.id), Some(false)), "{answered}");
    assert_eq!(s.mailbox.events.len(), events, "no second meeting beside it");
    assert_eq!(s.mailbox.event(second.id), Some(&second), "not changed");
    let waiting = outbox(&s, account);
    assert!(matches!(waiting.as_slice(), [(subject, part)] if subject.starts_with("Accepted:") && part.contains("RECURRENCE-ID")), "{waiting:?}");

    // Moved to four o'clock, and shown at two still: by its day, the 15th.
    let moved = "RECURRENCE-ID:20261015T140000Z\r\nDTSTART:20261015T160000Z\r\nDTEND:20261015T170000Z\r\nSEQUENCE:1\r\n";
    let request = mail(&mut s, account, "REQUEST", "uid-weekly", moved);
    assert_eq!(run(&mut s, "calendar.invitation", json!({"message": request}))["event"].as_u64(), Some(first.id));
    run(&mut s, "calendar.respond", json!({"message": request, "response": "decline", "send": true}));
    assert_eq!((s.mailbox.events.len(), s.mailbox.event(first.id)), (events, Some(&first)));

    // A day it doesn't show: nothing of it is there.
    let other = "RECURRENCE-ID:20261029T140000Z\r\nDTSTART:20261029T140000Z\r\nDTEND:20261029T150000Z\r\nSEQUENCE:22\r\n";
    let request = mail(&mut s, account, "REQUEST", "uid-weekly", other);
    assert_eq!(run(&mut s, "calendar.invitation", json!({"message": request}))["event"], Value::Null);
}

/// A meeting shown from a JMAP calendar is not changed by an answer from here (#1072): the
/// invitation, opened again, says what was answered, whatever the calendar still lists.
#[test]
fn an_answer_to_a_meeting_a_jmap_calendar_shows_is_what_the_message_says() {
    let mut s = Session::at(crate::sample::mailbox(now(), 0), now(), 0);
    let account = jmap_with_calendar(&mut s);
    let mut accepted = theirs("V3", "uid-accepted", clock(16, 9, 0));
    accepted.attendees[0].response = Response::Accepted;
    serve(&mut s, account, vec![theirs("V1", "uid-none", clock(15, 14, 0)), accepted]);
    let response = |said: &Value| said["answered"]["response"].as_str().map(str::to_string);

    // The calendar lists no answer: the one given from here is the one said.
    let request = mail(&mut s, account, "REQUEST", "uid-none", "");
    assert_eq!(run(&mut s, "calendar.invitation", json!({"message": request}))["answered"], Value::Null);
    run(&mut s, "calendar.respond", json!({"message": request, "response": "tentative", "send": true}));
    let said = run(&mut s, "calendar.invitation", json!({"message": request}));
    assert_eq!((response(&said).as_deref(), said["answered"]["at"].is_i64()), (Some("tentative"), true), "{said}");

    // The calendar lists an earlier acceptance, and it was declined from here since.
    let request = mail(&mut s, account, "REQUEST", "uid-accepted", "DTSTART:20261016T090000Z\r\nDTEND:20261016T100000Z\r\n");
    assert_eq!(response(&run(&mut s, "calendar.invitation", json!({"message": request}))).as_deref(), Some("accepted"));
    run(&mut s, "calendar.respond", json!({"message": request, "response": "decline", "send": true}));
    assert_eq!(response(&run(&mut s, "calendar.invitation", json!({"message": request}))).as_deref(), Some("declined"));
}

/// A meeting the owner answered while the JMAP calendar didn't show it yet went into a calendar on
/// this computer (#1072). When the server's copy comes with a later read, the copy made here goes and
/// the meeting is there once: the whole meeting, and one occurrence of a series, which the server
/// shows as an event of its own with the series' `UID`. The invitation, opened again, is about the
/// server's copy and says the answer given here. An occurrence the server doesn't show stays here.
#[test]
fn a_meeting_answered_before_its_jmap_calendar_showed_it_is_there_once_when_it_comes() {
    let mut s = Session::at(crate::sample::mailbox(now(), 0), now(), 0);
    let account = jmap_with_calendar(&mut s);
    let copies = |s: &Session, uid: &str| {
        let mut found: Vec<(bool, String)> = s
            .mailbox
            .events
            .values()
            .filter(|e| e.uid.split('#').next() == Some(uid))
            .map(|e| (e.origin.account == account, e.uid.clone()))
            .collect();
        found.sort();
        found
    };
    let whole = mail(&mut s, account, "REQUEST", "uid-later", "");
    run(&mut s, "calendar.respond", json!({"message": whole, "response": "accept", "send": false}));
    let one = "RECURRENCE-ID:20261022T140000Z\r\nDTSTART:20261022T140000Z\r\nDTEND:20261022T150000Z\r\n";
    let occurrence = mail(&mut s, account, "REQUEST", "uid-weekly", one);
    run(&mut s, "calendar.respond", json!({"message": occurrence, "response": "tentative", "send": false}));
    let unshown = "RECURRENCE-ID:20261029T140000Z\r\nDTSTART:20261029T140000Z\r\nDTEND:20261029T150000Z\r\n";
    let other = mail(&mut s, account, "REQUEST", "uid-weekly", unshown);
    run(&mut s, "calendar.respond", json!({"message": other, "response": "accept", "send": false}));
    assert_eq!(copies(&s, "uid-later").len(), 1);
    assert_eq!(copies(&s, "uid-weekly").len(), 2);

    // The next read brings the server's copies: the meeting, and the series as two occurrences.
    let events =
        vec![theirs("V1", "uid-later", clock(15, 14, 0)), theirs("V2", "uid-weekly", clock(15, 14, 0)), theirs("V3", "uid-weekly", clock(22, 14, 0))];
    let download = EventsDownload {
        account,
        email: "ada@example.org".into(),
        from: clock(1, 0, 0).to_timestamp(0),
        to: clock(28, 0, 0).to_timestamp(0),
        complete: true,
        events,
        ..Default::default()
    };
    let read = JmapMailResult { account, email: "ada@example.org".into(), partial: true, calendar_events: vec![download], ..Default::default() };
    crate::cmd::jmap_mail::apply_jmap_mail(&mut s, read).unwrap();
    assert_eq!(copies(&s, "uid-later"), vec![(true, "uid-later".to_string())]);
    let weekly = copies(&s, "uid-weekly");
    assert_eq!(weekly, vec![(false, "uid-weekly#20261029T140000Z".to_string()), (true, "uid-weekly".to_string()), (true, "uid-weekly".to_string())]);

    // Opened again: about the server's copy, with the answer given here.
    let shown = |s: &Session, id: &str| s.mailbox.events.values().find(|e| e.origin.id == id).map(|e| e.id);
    let said = run(&mut s, "calendar.invitation", json!({"message": whole}));
    assert_eq!((said["event"].as_u64(), said["answered"]["response"].as_str()), (shown(&s, "V1"), Some("accepted")), "{said}");
    let said = run(&mut s, "calendar.invitation", json!({"message": occurrence}));
    assert_eq!((said["event"].as_u64(), said["answered"]["response"].as_str()), (shown(&s, "V3"), Some("tentative")), "{said}");

    // A meeting shown already, answered: still once (the occurrence shown is not put a second time).
    let events = s.mailbox.events.len();
    let again = mail(&mut s, account, "REQUEST", "uid-weekly", one);
    run(&mut s, "calendar.respond", json!({"message": again, "response": "accept", "send": false}));
    assert_eq!(s.mailbox.events.len(), events);
}
