// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules a calendar change keeps on its way to an Exchange server: it names the version it
//! was made to, says only what changed, sends mail only with the owner's yes, and a change the
//! server refuses because the item changed there leaves the server's version.

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::Mutex;

use mailcraft_model::remote::{EventChangeKind, EventFields, EventOp, EventOutcome, EventRepeat, EventResult, EventsUpload};
use mailcraft_model::{Freq, Recurrence, Response};
use mailcraft_time::Date;

use crate::directory_run::sync_directory;
use crate::standin::response;

/// A server that answers each request with the next of its answers, and writes the requests down.
struct Script {
    answers: Mutex<VecDeque<String>>,
    asked: Mutex<Vec<String>>,
}

impl Script {
    fn new(answers: &[String]) -> Self {
        Self { answers: Mutex::new(answers.iter().cloned().collect()), asked: Mutex::new(Vec::new()) }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl crate::http::HttpExchange for Script {
    fn exchange(&self, request: &crate::http::HttpRequest) -> impl Future<Output = Result<crate::http::HttpResponse, crate::http::TransportError>> {
        self.asked.lock().unwrap().push(String::from_utf8_lossy(request.body()).into_owned());
        let body = self.answers.lock().unwrap().pop_front().unwrap_or_else(|| response("Nothing", ""));
        ready(Ok(crate::http::HttpResponse::new(200, body.into_bytes())))
    }
}

fn ok(operation: &str, items: &str) -> String {
    response(
        operation,
        &format!(
            r#"<m:{operation}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items>{items}</m:Items></m:{operation}ResponseMessage>"#
        ),
    )
}

fn refused(operation: &str, code: &str) -> String {
    response(
        operation,
        &format!(r#"<m:{operation}ResponseMessage ResponseClass="Error"><m:ResponseCode>{code}</m:ResponseCode></m:{operation}ResponseMessage>"#),
    )
}

fn deleted() -> String {
    response(
        "DeleteItem",
        r#"<m:DeleteItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:DeleteItemResponseMessage>"#,
    )
}

/// Send `op` up through `server`: its outcome.
fn push(server: &Script, op: EventOp) -> EventOutcome {
    let client = crate::Client::new("http://127.0.0.1/EWS/Exchange.asmx", crate::Secret::new("test")).unwrap();
    let request = mailcraft_model::sync::EwsDirectoryRequest {
        account: 1,
        email: "ada@example.org".into(),
        changes: Some(EventsUpload { ops: vec![op], ..Default::default() }),
        ..Default::default()
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let result = crate::standin::block_on(sync_directory(&client, server, &request, &cancel, &mut |_| true)).unwrap();
    result.uploaded.unwrap().outcomes.into_iter().next().unwrap()
}

fn update(fields: EventFields) -> EventOp {
    EventOp { kind: EventChangeKind::Update, remote: "e-1".into(), change_key: "ck-1".into(), fields, ..Default::default() }
}

#[test]
fn a_change_names_the_version_it_was_made_to_and_only_what_changed() {
    let server = Script::new(&[ok("UpdateItem", r#"<t:CalendarItem><t:ItemId Id="e-1" ChangeKey="ck-2"/></t:CalendarItem>"#)]);
    let outcome = push(&server, update(EventFields { title: Some("Board".into()), ..Default::default() }));
    assert_eq!((outcome.result, outcome.change_key.as_str()), (EventResult::Done, "ck-2"));
    let asked = server.asked();
    let [sent] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(sent.contains(r#"Id="e-1" ChangeKey="ck-1""#), "{sent}");
    assert!(sent.contains(r#"ConflictResolution="AutoResolve""#) && !sent.contains("AlwaysOverwrite"), "{sent}");
    assert!(sent.contains("item:Subject"), "{sent}");
    // Nothing else is set, and nothing is cleared.
    assert_eq!(sent.matches("<t:SetItemField>").count(), 1, "{sent}");
    assert!(!sent.contains("DeleteItemField"), "{sent}");
    // Not a meeting the owner said to tell anybody about.
    assert!(sent.contains(r#"SendMeetingInvitationsOrCancellations="SendToNone""#), "{sent}");
}

#[test]
fn a_change_without_a_version_to_name_is_not_sent() {
    let server = Script::new(&[]);
    let op = EventOp { change_key: String::new(), ..update(EventFields { title: Some("Board".into()), ..Default::default() }) };
    let outcome = push(&server, op);
    assert_eq!(outcome.result, EventResult::Refused);
    assert!(server.asked().iter().all(|sent| !sent.contains("UpdateItem")));
}

#[test]
fn a_change_to_an_item_changed_on_the_server_leaves_the_server_s_version() {
    for code in ["ErrorIrresolvableConflict", "ErrorStaleObject"] {
        let server = Script::new(&[refused("UpdateItem", code)]);
        let outcome = push(&server, update(EventFields { title: Some("Board".into()), ..Default::default() }));
        // Refused: the engine puts the server's version back and tells the owner.
        assert_eq!((outcome.result, outcome.error.as_str()), (EventResult::Refused, "it was changed on the server meanwhile"), "{code}");
    }
}

#[test]
fn a_series_rule_changed_without_its_time_counts_from_its_own_first_day() {
    let server = Script::new(&[ok("UpdateItem", r#"<t:CalendarItem><t:ItemId Id="e-1" ChangeKey="ck-2"/></t:CalendarItem>"#)]);
    let rule = Recurrence { freq: Freq::Monthly, interval: 1, ..Recurrence::default() };
    let first = Date { year: 2026, month: 10, day: 15 };
    push(&server, update(EventFields { repeat: Some(EventRepeat { rule: Some(rule), first }), ..Default::default() }));
    let sent = server.asked().concat();
    assert!(sent.contains("<t:DayOfMonth>15</t:DayOfMonth>"), "{sent}");
    assert!(sent.contains("<t:StartDate>2026-10-15</t:StartDate>"), "{sent}");
    assert!(!sent.contains("1970"), "{sent}");
}

#[test]
fn a_deletion_names_its_version_and_cancels_only_with_the_owner_s_yes() {
    let server = Script::new(&[deleted()]);
    let op = EventOp { kind: EventChangeKind::Delete, remote: "e-1".into(), change_key: "ck-1".into(), ..Default::default() };
    assert_eq!(push(&server, op).result, EventResult::Done);
    let sent = server.asked().concat();
    assert!(sent.contains(r#"ChangeKey="ck-1""#) && sent.contains(r#"SendMeetingCancellations="SendToNone""#), "{sent}");
}

fn answer(send: bool) -> EventOp {
    EventOp {
        kind: EventChangeKind::Respond,
        remote: "e-1".into(),
        change_key: "ck-1".into(),
        response: Response::Declined,
        send,
        comment: "Away that week".into(),
        ..Default::default()
    }
}

#[test]
fn an_answer_is_sent_by_the_server_only_with_the_owner_s_yes() {
    // Sent: the server sends it, with the note.
    let server = Script::new(&[ok("CreateItem", "")]);
    assert_eq!(push(&server, answer(true)).result, EventResult::Done);
    let asked = server.asked();
    let [sent] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(sent.contains(r#"MessageDisposition="SendAndSaveCopy""#) && sent.contains("Away that week"), "{sent}");
    assert!(sent.contains(r#"<t:ReferenceItemId Id="e-1" ChangeKey="ck-1""#), "{sent}");

    // Not sent: only saved, without the note, and what the server saved is deleted again.
    let draft = r#"<t:MeetingResponseMessage><t:ItemId Id="d-1" ChangeKey="dk-1"/></t:MeetingResponseMessage>"#;
    let server = Script::new(&[ok("CreateItem", draft), deleted()]);
    assert_eq!(push(&server, answer(false)).result, EventResult::Done);
    let asked = server.asked();
    let [made, gone] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(made.contains(r#"MessageDisposition="SaveOnly""#) && !made.contains("SendAndSaveCopy"), "{made}");
    assert!(!made.contains("Away that week"), "{made}");
    assert!(gone.contains("<m:DeleteItem") && gone.contains(r#"Id="d-1""#) && gone.contains("SoftDelete"), "{gone}");
}

#[test]
fn an_answer_to_an_older_version_of_the_meeting_leaves_the_server_s() {
    let server = Script::new(&[refused("CreateItem", "ErrorIrresolvableConflict")]);
    let outcome = push(&server, answer(true));
    assert_eq!((outcome.result, outcome.error.as_str()), (EventResult::Refused, "it was changed on the server meanwhile"));
}

#[test]
fn a_meeting_forwarded_without_the_owner_s_yes_writes_to_nobody() {
    let server = Script::new(&[]);
    let op = EventOp {
        kind: EventChangeKind::Forward,
        remote: "e-1".into(),
        to: vec![mailcraft_model::Address::new("Bo", "bo@example.org")],
        send: false,
        ..Default::default()
    };
    assert_ne!(push(&server, op).result, EventResult::Done);
    assert!(server.asked().is_empty());
}

/// One occurrence of a series, as a calendar view gives it.
fn occurrence(id: &str, key: &str, uid: &str, start: &str) -> String {
    format!(
        r#"<t:CalendarItem><t:ItemId Id="{id}" ChangeKey="{key}"/><t:Start>{start}</t:Start><t:End>{start}</t:End><t:UID>{uid}</t:UID><t:CalendarItemType>Occurrence</t:CalendarItemType></t:CalendarItem>"#
    )
}

/// A `GetItem` answer: one message for each of `items`, the item whole, or (`None`) an error.
fn whole(items: &[Option<String>]) -> String {
    let messages: String = items
        .iter()
        .map(|item| match item {
            Some(item) => format!(
                r#"<m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items>{item}</m:Items></m:GetItemResponseMessage>"#
            ),
            None => r#"<m:GetItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode><m:Items/></m:GetItemResponseMessage>"#.to_owned(),
        })
        .collect();
    response("GetItem", &messages)
}

fn view(items: &str) -> String {
    response(
        "FindItem",
        &format!(
            r#"<m:FindItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:RootFolder IncludesLastItemInRange="true"><t:Items>{items}</t:Items></m:RootFolder></m:FindItemResponseMessage>"#
        ),
    )
}

#[test]
fn one_occurrence_of_a_series_is_found_by_its_time_and_deleted_alone() {
    let at = mailcraft_time::iso_to_timestamp("2026-10-14T09:00:00Z", 0).unwrap();
    let items = [
        occurrence("o-13", "k-13", "uid-1", "2026-10-13T09:00:00Z"),
        occurrence("o-14", "k-14", "uid-1", "2026-10-14T09:00:00Z"),
        // Another series at the same time.
        occurrence("x-14", "k-x", "uid-2", "2026-10-14T09:00:00Z"),
    ]
    .concat();
    let read = whole(&[
        Some(occurrence("o-13", "k-13", "uid-1", "2026-10-13T09:00:00Z")),
        Some(occurrence("o-14", "k-14", "uid-1", "2026-10-14T09:00:00Z")),
    ]);
    let server =
        Script::new(&[ok("GetItem", r#"<t:CalendarItem><t:ItemId Id="s-1"/><t:UID>uid-1</t:UID></t:CalendarItem>"#), view(&items), read, deleted()]);
    let op = EventOp { kind: EventChangeKind::Delete, series: "s-1".into(), occurrence: at, ..Default::default() };
    assert_eq!(push(&server, op).result, EventResult::Done);
    let asked = server.asked();
    let [uid, listed, read, gone] = asked.as_slice() else { panic!("{asked:?}") };
    // The list asks for nothing a list can't give; the occurrences of that series are read whole.
    assert!(!listed.contains("item:Body") && !listed.contains("calendar:Recurrence"), "{listed}");
    assert!(read.contains(r#"Id="o-14""#) && !read.contains(r#"Id="x-14""#), "{read}");
    assert!(uid.contains(r#"<t:ItemId Id="s-1""#), "{uid}");
    assert!(gone.contains(r#"Id="o-14" ChangeKey="k-14""#), "{gone}");

    // The day is no longer there: gone, and nothing is deleted.
    let server = Script::new(&[ok("GetItem", r#"<t:CalendarItem><t:ItemId Id="s-1"/><t:UID>uid-1</t:UID></t:CalendarItem>"#), view("")]);
    let op = EventOp { kind: EventChangeKind::Delete, series: "s-1".into(), occurrence: at, ..Default::default() };
    assert_eq!(push(&server, op).result, EventResult::Gone);
    assert!(server.asked().iter().all(|sent| !sent.contains("<m:DeleteItem")));
}

#[test]
fn one_occurrence_changed_becomes_the_series_exception_under_its_own_name() {
    let at = mailcraft_time::iso_to_timestamp("2026-10-14T09:00:00Z", 0).unwrap();
    let server = Script::new(&[
        ok("GetItem", r#"<t:CalendarItem><t:ItemId Id="s-1"/><t:UID>uid-1</t:UID></t:CalendarItem>"#),
        view(&occurrence("o-14", "k-14", "uid-1", "2026-10-14T09:00:00Z")),
        whole(&[Some(occurrence("o-14", "k-14", "uid-1", "2026-10-14T09:00:00Z"))]),
        ok("UpdateItem", r#"<t:CalendarItem><t:ItemId Id="o-14" ChangeKey="k-15"/></t:CalendarItem>"#),
    ]);
    let op = EventOp {
        kind: EventChangeKind::Update,
        series: "s-1".into(),
        occurrence: at,
        fields: EventFields { location: Some("Room 2".into()), ..Default::default() },
        ..Default::default()
    };
    let outcome = push(&server, op);
    assert_eq!((outcome.result, outcome.remote.as_str(), outcome.change_key.as_str()), (EventResult::Done, "o-14", "k-15"));
    let asked = server.asked();
    assert!(asked.get(3).is_some_and(|sent| sent.contains(r#"Id="o-14" ChangeKey="k-14""#) && sent.contains("calendar:Location")), "{asked:?}");
}

#[test]
fn a_new_event_carries_its_mark_so_that_a_lost_answer_is_not_made_twice() {
    let server = Script::new(&[ok("CreateItem", r#"<t:CalendarItem><t:ItemId Id="e-9" ChangeKey="ck-9"/></t:CalendarItem>"#), ok("UpdateItem", "")]);
    let op = EventOp {
        kind: EventChangeKind::Create,
        token: "mc-token-1".into(),
        fields: EventFields { title: Some("Lunch".into()), ..Default::default() },
        ..Default::default()
    };
    assert_eq!(push(&server, op).result, EventResult::Done);
    let made = server.asked().into_iter().next().unwrap();
    assert!(made.contains(r#"PropertyName="MailCraftToken""#) && made.contains("<t:Value>mc-token-1</t:Value>"), "{made}");
    // And a read brings it back.
    let read = format!(
        r#"<t:CalendarItem><t:ItemId Id="e-9" ChangeKey="ck-9"/><t:Start>2026-10-14T09:00:00Z</t:Start><t:End>2026-10-14T10:00:00Z</t:End><t:ExtendedProperty><t:ExtendedFieldURI PropertySetId="{}" PropertyName="MailCraftToken" PropertyType="String"/><t:Value>mc-token-1</t:Value></t:ExtendedProperty></t:CalendarItem>"#,
        "6F1C3D2E-8A4B-4C5D-9E7F-1A2B3C4D5E6F"
    );
    let find = crate::directory::FindItems::new("f-1", 0, 10);
    let reply = crate::reply::Reply::parse(view(&read).as_bytes()).unwrap();
    let page = find.answer(&reply).unwrap();
    assert_eq!(page.items[0].token, "mc-token-1");
    // Asked for when items are read whole, not in a list.
    assert!(crate::directory::GetCalendarItems::new(&["e-9".to_owned()]).element().write().contains("MailCraftToken"));
}

/// A calendar is read as a list of what is in it, then each item whole, a batch to a request: an
/// item the server can't give fails that item alone, and the read is then not taken for whole
/// (so nothing missing from it is taken for gone).
#[test]
fn a_calendar_is_listed_then_read_whole_and_an_item_that_fails_fails_alone() {
    let single = |id: &str| {
        format!(
            r#"<t:CalendarItem><t:ItemId Id="{id}" ChangeKey="k"/><t:Subject>{id}</t:Subject><t:Body BodyType="Text">Notes</t:Body><t:Start>2026-10-14T09:00:00Z</t:Start><t:End>2026-10-14T10:00:00Z</t:End><t:CalendarItemType>Single</t:CalendarItemType></t:CalendarItem>"#
        )
    };
    let listed = format!("{}{}", single("a-1"), single("a-2"));
    let server = Script::new(&[view(""), view(&listed), whole(&[Some(single("a-1")), None])]);
    let client = crate::Client::new("http://127.0.0.1/EWS/Exchange.asmx", crate::Secret::new("test")).unwrap();
    let folder = crate::folder::FolderInfo {
        id: crate::folder::FolderId::new("f-1").unwrap(),
        change_key: None,
        display_name: "Calendar".into(),
        total_count: None,
        unread_count: None,
        child_folder_count: None,
        class: "IPF.Appointment".into(),
        rights: mailcraft_model::Rights::Edit,
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut wait = |_| true;
    let mut run = crate::run::Run {
        client: &client,
        exchange: &server,
        cancel: &cancel,
        wait: &mut wait,
        shape: crate::items::Shape::Full,
        flag_lacking: false,
        read_unsaid: false,
        own: Default::default(),
        reread_folders: false,
        needs_change_key: false,
        recipients_unsaid: false,
        store: crate::folder::Store::Primary,
    };
    let Some(Ok(read)) = crate::standin::block_on(run.read_events(&folder, "", 0, 2_000_000_000, false)) else { panic!("not read") };
    assert_eq!(read.events.iter().map(|e| (e.id.as_str(), e.description.as_str())).collect::<Vec<_>>(), [("a-1", "Notes")]);
    assert!(!read.complete);
    let asked = server.asked();
    assert!(asked.iter().take(2).all(|sent| sent.contains("<t:BaseShape>IdOnly</t:BaseShape>") && !sent.contains("item:Body")), "{asked:?}");
    assert!(asked.get(2).is_some_and(|sent| sent.contains("<m:GetItem") && sent.contains("item:Body") && sent.contains(r#"Id="a-2""#)), "{asked:?}");
}
