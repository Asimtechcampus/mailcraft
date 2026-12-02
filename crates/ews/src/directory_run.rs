// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A calendar run for an Exchange server account: the calendar changes made here go up, then
//! the account's calendars come down ([MS-OXWSCORE], [MS-OXWSCAL]).
//!
//! It speaks through a [`Client`] over any [`HttpExchange`] and reads no clock and starts no
//! thread. A busy server is waited for as in a mail run ([`crate::run::sync_mail`]).
//!
//! **The calendar** is read as a `CalendarView` for the stretch asked for: a recurring series
//! comes as its occurrences, and the series itself is read beside them in a second pass so that
//! a rule the mailbox can keep is kept.
//!
//! **A shared mailbox open under the account** has its calendars read with the owner's sign-in by
//! putting its address in every folder request (`t:Mailbox`, [MS-OXWSFOLD]), never by an
//! administrator's right: the server answers only what the owner was given access to.

use std::sync::atomic::AtomicBool;

use mailcraft_model::remote::{CalendarsDownload, EventOutcome, EventResult, EventsDownload, EventsUploaded, RemoteCalendar, RemoteEvent, RemoteEventKind};

use crate::client::Client;
use crate::directory::{self, Answer};
use crate::error::ResponseCode;
use crate::folder::{DistinguishedFolder, FindFolder, FolderInfo, GetFolder};
use crate::http::HttpExchange;
use crate::run::{Asked, Run, Stop};
use crate::soap::Element;

/// How many pages of one listing are followed.
const MAX_PAGES: usize = 200;
/// Most calendar folders a listing keeps, and most series one calendar's read keeps.
const MAX_FOLDERS_LISTED: usize = 1_000;
const MAX_SERIES: usize = 5_000;
/// Most changes one run carries of each kind.
const MAX_CHANGES: usize = 5_000;

/// Read the directory of `request`: the changes first, then the folders and what they hold.
pub async fn sync_directory<E: HttpExchange>(
    client: &Client,
    exchange: &E,
    request: &mailcraft_model::sync::EwsDirectoryRequest,
    cancel: &AtomicBool,
    wait: &mut dyn FnMut(u32) -> bool,
) -> mailcraft_model::sync::EwsDirectoryResult {
    let mut run = Run {
        client,
        exchange,
        cancel,
        wait,
        shape: crate::items::Shape::Full,
        flag_lacking: false,
        read_unsaid: false,
        own: Default::default(),
        reread_folders: false,
        needs_change_key: false,
        recipients_unsaid: false,
        store: crate::folder::Store::Primary,
    };
    let mut out = mailcraft_model::sync::EwsDirectoryResult {
        account: request.account,
        email: request.email.clone(),
        url: request.url.clone(),
        ..Default::default()
    };
    if let Err(stop) = run.directory(request, &mut out).await {
        // (A run stopped part way lists only some of the calendars: none is taken for gone.)
        if let Some(list) = out.calendars.as_mut() {
            list.complete = false;
        }
        match stop {
            Asked::Stop(why) => stop_line(why, &mut out),
            Asked::Code(_) | Asked::Bad | Asked::Lost | Asked::Unreadable => {
                out.errors.push("The server's answer for the calendar couldn't be used".to_owned());
            }
        }
    }
    out.errors.truncate(mailcraft_model::sync::MAX_EWS_ERRORS);
    out
}

/// What a stop says, in words that name nothing of the server.
fn stop_line(stop: Stop, out: &mut mailcraft_model::sync::EwsDirectoryResult) {
    match stop {
        Stop::Cancelled => {}
        Stop::Auth => out.auth_refused = true,
        Stop::Busy(seconds) => out.busy_for = Some(seconds.max(1)),
        Stop::Tls => out.errors.push("Couldn't set up a secure connection with the server".to_owned()),
        Stop::Unreachable => out.errors.push("Couldn't reach the server".to_owned()),
        Stop::Line(text) => out.errors.push(text.to_owned()),
    }
}

impl<E: HttpExchange> Run<'_, E> {
    async fn directory(
        &mut self,
        request: &mailcraft_model::sync::EwsDirectoryRequest,
        out: &mut mailcraft_model::sync::EwsDirectoryResult,
    ) -> Result<(), Asked> {
        let mailbox = request.mailbox.trim();
        let mailbox = (!mailbox.is_empty()).then_some(mailbox);
        // What was changed here goes first, as mail does.
        if let Some(upload) = &request.changes {
            let mut uploaded = EventsUploaded { account: request.account, email: request.email.clone(), ..Default::default() };
            for op in upload.ops.iter().take(MAX_CHANGES) {
                uploaded.outcomes.push(self.push_event(op, &upload.zone, &request.email).await);
            }
            out.uploaded = Some(uploaded);
        }
        // The account's calendars: a refused or changed item is then read as the server has it.
        if request.calendars {
            match self.read_calendars(request, mailbox, out).await {
                Ok(()) => {}
                Err(Asked::Stop(stop)) => return Err(Asked::Stop(stop)),
                Err(_) => out.errors.push("Couldn't read the calendars from the server".to_owned()),
            }
        }
        Ok(())
    }

    /// The calendar folders: the default one first, then every other folder of the calendar class
    /// below the top of the mailbox, and whether that list is whole.
    async fn calendar_folders(&mut self, mailbox: Option<&str>) -> Result<(Option<FolderInfo>, Vec<FolderInfo>, bool), Asked> {
        let mut get = GetFolder::new(&[DistinguishedFolder::Calendar]).full();
        if let Some(address) = mailbox {
            get = get.in_mailbox(address);
        }
        let default = match self
            .ask(&get.element(), &|reply| {
                let mut answers = get.answer(reply)?;
                if answers.len() != 1 {
                    return Err(crate::Error::Unexpected);
                }
                answers.pop().ok_or(crate::Error::Unexpected)?
            })
            .await
        {
            Ok(folder) => Some(folder),
            Err(Asked::Code(ResponseCode::FolderNotFound | ResponseCode::NonExistentMailbox)) => None,
            Err(other) => return Err(other),
        };
        let mut all: Vec<FolderInfo> = Vec::new();
        let mut complete = false;
        let mut offset = 0u32;
        for _ in 0..MAX_PAGES {
            let mut find = FindFolder::new(DistinguishedFolder::MessageRoot, true, offset, 512);
            if let Some(address) = mailbox {
                find = find.in_mailbox(address);
            }
            let page = match self.ask(&find.element(), &|reply| find.answer(reply)).await {
                Ok(page) => page,
                // (A server that lets the owner into the folder it is given but not list the
                // mailbox — Grommunio does — still has that folder.)
                Err(Asked::Code(ResponseCode::AccessDenied | ResponseCode::FolderNotFound | ResponseCode::NonExistentMailbox))
                    if mailbox.is_some() && default.is_some() =>
                {
                    let default = default.clone().into_iter().collect::<Vec<_>>();
                    return Ok((default.first().cloned(), default, false));
                }
                Err(other) => return Err(other),
            };
            let before = page.folders.len();
            all.extend(page.folders.into_iter().filter(|folder| folder.class.eq_ignore_ascii_case(directory::CALENDAR_CLASS)));
            if all.len() > MAX_FOLDERS_LISTED {
                // (A mailbox with more calendars than are kept: what was listed is not the whole.)
                all.truncate(MAX_FOLDERS_LISTED);
                break;
            }
            if page.last || before == 0 {
                complete = page.last;
                break;
            }
            offset = offset.saturating_add(u32::try_from(before).unwrap_or(u32::MAX));
        }
        // The default calendar first, wherever the listing put it: it is never the one left out
        // when there are more calendars than are kept (CodeRabbit on #962).
        if let Some(default) = &default {
            all.retain(|folder| folder.id != default.id);
            all.insert(0, default.clone());
        }
        Ok((default, all, complete))
    }

    /// The account's calendars and their events in `request.from..request.to`, into `out`. A
    /// calendar whose events can't be read is said and left as it is here; the others are read.
    async fn read_calendars(
        &mut self,
        request: &mailcraft_model::sync::EwsDirectoryRequest,
        mailbox: Option<&str>,
        out: &mut mailcraft_model::sync::EwsDirectoryResult,
    ) -> Result<(), Asked> {
        let (default, folders, complete) = self.calendar_folders(mailbox).await?;
        let mut list = CalendarsDownload {
            account: request.account,
            email: request.email.clone(),
            complete: complete && folders.len() <= mailcraft_model::remote::MAX_REMOTE_CALENDARS,
            ..Default::default()
        };
        // (The stretch as asked for: a request's own check keeps it ordered and bounded.)
        let (from, to) = (request.from, request.to.max(request.from.saturating_add(1)));
        for folder in folders.iter().take(mailcraft_model::remote::MAX_REMOTE_CALENDARS) {
            let main = default.as_ref().is_some_and(|default| default.id == folder.id);
            // (The main calendar's events come with no calendar id, as a Microsoft account's do;
            // the list names it by its real id, and `apply_calendars` makes its origin empty.)
            let remote_id = if main { String::new() } else { folder.id.as_str().to_owned() };
            list.calendars.push(RemoteCalendar {
                id: folder.id.as_str().to_owned(),
                name: if main { String::new() } else { clean_name(&folder.display_name) },
                group: "My Calendars".to_owned(),
                rights: folder.rights,
                main,
                ..Default::default()
            });
            match self.read_events(folder, &remote_id, from, to, mailbox.is_some()).await {
                Ok(mut download) => {
                    download.account = request.account;
                    download.email = request.email.clone();
                    out.events.push(download);
                }
                Err(Asked::Stop(stop)) => {
                    out.calendars = Some(list);
                    return Err(Asked::Stop(stop));
                }
                // (One calendar that can't be read keeps what is here of it; the others are read.)
                Err(_) => {
                    list.complete = false;
                    out.errors.push("Couldn't read a calendar from the server".to_owned());
                }
            }
        }
        out.calendars = Some(list);
        Ok(())
    }

    /// One calendar's events in `from..to`: the series themselves (their rules, and the days
    /// changed or left out of them), then a `CalendarView` of the stretch.
    async fn read_events(&mut self, folder: &FolderInfo, remote_id: &str, from: i64, to: i64, plain: bool) -> Result<EventsDownload, Asked> {
        let mut masters: Vec<RemoteEvent> = Vec::new();
        let mut by_uid: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        // The series themselves: `FindItem` without a view returns them, and their occurrences
        // are the `CalendarView` below.
        let mut offset = 0u32;
        let mut masters_complete = false;
        for _ in 0..MAX_PAGES {
            let find = directory::FindItems::new(folder.id.as_str(), offset, directory::MAX_PAGE);
            let find = if plain { find.plain() } else { find };
            let page = self.ask(&find.element(), &|reply| find.answer(reply)).await?;
            for event in page.items {
                if event.kind == RemoteEventKind::SeriesMaster && masters.len() < MAX_SERIES {
                    if !event.uid.is_empty() {
                        by_uid.insert(event.uid.clone(), event.id.clone());
                    }
                    masters.push(event);
                }
            }
            // (By what the server listed, read or not: an item that can't be read is neither
            // asked for twice nor the end of the listing, CodeRabbit on #962.)
            if page.last || page.listed == 0 {
                masters_complete = page.last;
                break;
            }
            offset = offset.saturating_add(u32::try_from(page.listed).unwrap_or(u32::MAX));
        }
        let mut download = EventsDownload {
            account: 0,
            email: String::new(),
            calendar: remote_id.to_owned(),
            from,
            to,
            complete: masters_complete,
            events: Vec::new(),
            has_categories: true,
            has_options: true,
            ..Default::default()
        };
        download.events.extend(masters.into_iter().filter(|event| event.recurrence.is_some()));
        // CalendarView has no offset. A long appointment can overlap both halves of a
        // truncated view, so cover both time ranges and keep each returned item only once.
        let mut windows = vec![(from, to)];
        let mut seen = std::collections::HashSet::new();
        for _ in 0..MAX_PAGES {
            let Some((start, end)) = windows.pop() else { break };
            let find = directory::FindItems::new(folder.id.as_str(), 0, directory::MAX_PAGE).view(start, end);
            let find = if plain { find.plain() } else { find };
            let page = self.ask(&find.element(), &|reply| find.answer(reply)).await?;
            if !page.last {
                let middle = start.midpoint(end);
                if middle > start && middle < end {
                    windows.push((middle, end));
                    windows.push((start, middle));
                } else {
                    download.complete = false;
                }
            }
            for mut event in page.items {
                if !seen.insert(event.id.clone()) {
                    continue;
                }
                if matches!(event.kind, RemoteEventKind::Occurrence | RemoteEventKind::Exception) {
                    if let Some(master) = by_uid.get(&event.uid) {
                        event.series.clone_from(master);
                    } else {
                        // (A series master that could not be read: what is here is an event of
                        // its own, so that it is never taken for a day of a series that isn't
                        // known here.)
                        event.kind = RemoteEventKind::Single;
                    }
                }
                if event.kind != RemoteEventKind::SeriesMaster {
                    download.events.push(event);
                }
                if download.events.len() >= mailcraft_model::remote::MAX_EVENTS {
                    download.complete = false;
                    return Ok(download);
                }
            }
        }
        download.complete &= windows.is_empty();
        Ok(download)
    }

    async fn push_event(&mut self, op: &mailcraft_model::remote::EventOp, zone: &str, email: &str) -> EventOutcome {
        let zone = op.fields.zones.as_ref().map(|zones| zones.start.as_str()).filter(|zone| !zone.trim().is_empty()).unwrap_or(zone);
        let mut outcome = EventOutcome { op: op.clone(), ..Default::default() };
        if op.remote.is_empty() && op.kind != mailcraft_model::remote::EventChangeKind::Create {
            outcome.result = EventResult::Refused;
            outcome.error = "the server's copy of this event is not known here".to_owned();
            return outcome;
        }
        let result = match op.kind {
            mailcraft_model::remote::EventChangeKind::Respond => {
                if op.remote.is_empty() {
                    Err(Asked::Bad)
                } else {
                    let answer = match op.response {
                        mailcraft_model::Response::Accepted => Answer::Accept,
                        mailcraft_model::Response::Tentative => Answer::Tentative,
                        mailcraft_model::Response::Declined => Answer::Decline,
                        mailcraft_model::Response::None => Answer::Tentative,
                    };
                    let element = directory::meeting_answer(answer, &op.remote, &op.comment);
                    self.ask_once(&element, &|reply| directory::answered(reply)).await.map(|()| (op.remote.clone(), String::new()))
                }
            }
            mailcraft_model::remote::EventChangeKind::Forward => {
                if op.remote.is_empty() || op.to.is_empty() {
                    Err(Asked::Bad)
                } else {
                    let element = forward_item(&op.remote, &op.to, &op.comment);
                    self.ask_once(&element, &|reply| directory::answered(reply)).await.map(|()| (op.remote.clone(), String::new()))
                }
            }
            mailcraft_model::remote::EventChangeKind::Delete => {
                let element = directory::delete_item(&op.remote, "", op.cancel, false);
                self.ask(&element, &|reply| directory::deleted(reply)).await.map(|()| (String::new(), String::new()))
            }
            mailcraft_model::remote::EventChangeKind::Create | mailcraft_model::remote::EventChangeKind::Update => {
                let event = event_from_fields(op, zone);
                if op.kind == mailcraft_model::remote::EventChangeKind::Create {
                    let folder = (!op.calendar.is_empty()).then_some(op.calendar.as_str());
                    // The appointment is the account's own: its organizer is its owner, which a
                    // server doesn't always fill in by itself (see `calendar_item`).
                    let sender = mailcraft_model::Address::new(email, email);
                    let element = directory::create_item(folder, directory::calendar_item(&event, zone, Some(&sender)), op.send);
                    let made = self.ask_once(&element, &|reply| directory::saved(reply, "CreateItem")).await;
                    let made = match made {
                        // A server that doesn't take those properties still takes the appointment.
                        Err(Asked::Code(
                            ResponseCode::InvalidPropertyRequest | ResponseCode::InvalidPropertyForOperation | ResponseCode::SchemaValidation,
                        )) => {
                            log::info!("ews calendar: the server refused an appointment's sender properties; it is made without them");
                            let element = directory::create_item(folder, directory::calendar_item(&event, zone, None), op.send);
                            self.ask_once(&element, &|reply| directory::saved(reply, "CreateItem")).await
                        }
                        other => other,
                    };
                    match made {
                        // Once more as a change: a server that ignored them in the create (some
                        // Grommunio versions do) then keeps the organizer, and the appointment is
                        // not left without one.
                        Ok((id, key)) if !id.is_empty() => {
                            let change = directory::sender_change(&id, &key, &sender);
                            let _ = self.ask_once(&change, &|reply| directory::saved(reply, "UpdateItem")).await;
                            Ok((id, key))
                        }
                        other => other,
                    }
                } else {
                    let element = directory::update_event(&op.fields, &op.remote, "", op.send, zone);
                    self.ask(&element, &|reply| directory::acknowledged(reply, "UpdateItem")).await.map(|()| (String::new(), String::new()))
                }
            }
        };
        match result {
            Ok((id, key)) => {
                outcome.result = EventResult::Done;
                if !id.is_empty() {
                    outcome.remote = id;
                } else if op.kind == mailcraft_model::remote::EventChangeKind::Create {
                    // (A create always gives an id; without one nothing can find it again.)
                    outcome.result = EventResult::Failed;
                    outcome.error = "the server didn't say which event it made".to_owned();
                }
                outcome.change_key = key;
            }
            Err(Asked::Code(ResponseCode::ItemNotFound | ResponseCode::FolderNotFound)) => outcome.result = EventResult::Gone,
            Err(Asked::Code(ResponseCode::AccessDenied)) => outcome.result = EventResult::Denied,
            Err(Asked::Code(ResponseCode::ServerBusy)) => outcome.result = EventResult::Failed,
            Err(Asked::Stop(Stop::Busy(seconds))) => {
                outcome.result = EventResult::Failed;
                outcome.retry_after = Some(seconds.max(1));
            }
            Err(Asked::Stop(Stop::Auth)) => {
                outcome.result = EventResult::Failed;
                outcome.error = "the server turned the sign-in down".to_owned();
            }
            Err(Asked::Stop(Stop::Unreachable | Stop::Tls)) => {
                outcome.result = EventResult::Failed;
                outcome.error = "the server couldn't be reached".to_owned();
            }
            Err(Asked::Code(_)) => {
                outcome.result = EventResult::Refused;
                outcome.error = "the server won't do it".to_owned();
            }
            Err(_) => {
                outcome.result = EventResult::Failed;
                outcome.error = "the server's answer couldn't be used".to_owned();
            }
        }
        outcome
    }
}

/// The name a calendar is shown under.
fn clean_name(name: &str) -> String {
    let name = name.chars().filter(|c| !c.is_control()).take(255).collect::<String>();
    if name.trim().is_empty() { "Calendar".to_owned() } else { name }
}

/// An event from the fields an upload says.
fn event_from_fields(op: &mailcraft_model::remote::EventOp, _zone: &str) -> RemoteEvent {
    let fields = &op.fields;
    let (start, end, all_day) = fields.time.map_or((0, 0, false), |time| (time.start, time.end.max(time.start), time.all_day));
    let recurrence = fields.repeat.as_ref().and_then(|repeat| repeat.rule.clone());
    RemoteEvent {
        id: op.remote.clone(),
        token: op.token.clone(),
        title: fields.title.clone().unwrap_or_default(),
        location: fields.location.clone().unwrap_or_default(),
        description: fields.description.clone().unwrap_or_default(),
        start,
        end,
        all_day,
        show_as: fields.show_as.unwrap_or_default(),
        private: fields.private.unwrap_or(false),
        reminder_minutes: fields.reminder.as_ref().map(|reminder| reminder.minutes),
        recurrence,
        series_day: fields.repeat.as_ref().map(|repeat| repeat.first),
        attendees: fields.attendees.clone().unwrap_or_default(),
        categories: fields.categories.clone().unwrap_or_default(),
        importance: fields.importance.unwrap_or_default(),
        options: mailcraft_model::ResponseOptions {
            request_responses: fields.request_responses.unwrap_or(true),
            allow_proposals: fields.allow_proposals.unwrap_or(true),
        },
        ..RemoteEvent::default()
    }
}

/// `CreateItem` with a `ForwardItem` for a meeting sent on to other people.
fn forward_item(id: &str, to: &[mailcraft_model::Address], comment: &str) -> Element {
    let mut item = Element::new("t:ForwardItem").child(Element::new("t:ReferenceItemId").attr("Id", id));
    let recipients = to.iter().filter(|address| !address.email.trim().is_empty()).fold(Element::new("t:ToRecipients"), |list, address| {
        let mut mailbox = Element::new("t:Mailbox");
        if !address.name.trim().is_empty() {
            mailbox = mailbox.child(Element::new("t:Name").text(address.name.trim()));
        }
        list.child(mailbox.child(Element::new("t:EmailAddress").text(address.email.trim())))
    });
    item = item.child(recipients);
    if !comment.trim().is_empty() {
        item = item.child(Element::new("t:Body").attr("BodyType", "Text").text(comment));
    }
    Element::new("m:CreateItem").child(Element::new("m:Items").child(item))
}

#[cfg(test)]
#[path = "directory_run_tests.rs"]
mod tests;
