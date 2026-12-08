// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A message an Exchange server account sent stays in its Sent Items here, in its conversation, from
//! the moment the server took it; the copy the server files comes down runs later and is taken for
//! it, never a second one. (Before, the message was forgotten when it went and its copy was in no
//! list, and in no conversation, for the two or three runs it took to come down.)

use mailcraft_model::sync::{EwsMailResult, EwsMessagePage, GraphMessage, SendDone, SendOutcome, ServerMessage};
use mailcraft_model::{Address, FolderKind, Id};
use serde_json::json;

use super::up_tests::{piece, setup, took};
use super::{apply_ews_mail, ews_mail_request};
use crate::Session;

/// A reply to `original`, sent: its id and the run that offers it.
fn reply(s: &mut Session, account: Id, original: Id) -> Id {
    let id = reply_queued(s, original);
    assert!(asked(s, account).contains(&id), "it waits in the Outbox to be sent");
    id
}

/// A reply to `original` put in the Outbox, no run asked for yet.
fn reply_queued(s: &mut Session, original: Id) -> Id {
    s.run("mail.reply", &json!({"id": original})).unwrap();
    s.run("compose.set", &json!({"body": "Here is the list."})).unwrap();
    s.run("compose.send", &json!({})).unwrap()["id"].as_u64().unwrap()
}

/// A run asked for as the host asks for one: the messages it sends.
fn asked(s: &mut Session, account: Id) -> Vec<Id> {
    let request = s.run("sync.ewsRequest", &json!({"account": account})).unwrap();
    request["sends"].as_array().map(|sends| sends.iter().filter_map(|send| send["message"].as_u64()).collect()).unwrap_or_default()
}

fn went(s: &mut Session, account: Id, message: Id) {
    let done = SendDone { message, outcome: SendOutcome::Sent, ..Default::default() };
    took(s, account, EwsMailResult { sent: vec![done], partial: true, ..piece(account) });
}

#[test]
fn a_reply_that_went_stays_in_sent_items_and_in_its_conversation_while_the_servers_copy_is_to_come() {
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    went(&mut s, account, id);

    let sent = s.mailbox.folder_of_kind(account, FolderKind::Sent).unwrap();
    let m = s.mailbox.message(id).expect("the message that went is not forgotten");
    assert_eq!((m.folder, m.account, m.read, m.draft), (sent, account, true, false), "in Sent Items, as what was sent");
    assert!(m.server.is_none() && m.held.is_empty() && !m.sending);
    // Sent: not offered to the server again.
    assert!(ews_mail_request(&s, account, false).unwrap().sends.is_empty());
    // The original says it was answered, and the conversation holds both.
    assert!(s.mailbox.message(original).unwrap().answered);
    let conversation = s.run("mail.get", &json!({"id": original})).unwrap()["conversation"].clone();
    assert!(conversation.as_array().is_some_and(|c| c.iter().any(|x| x.as_u64() == Some(id)) && c.len() == 2), "{conversation}");
}

#[test]
fn the_servers_copy_of_a_sent_reply_is_taken_for_the_message_kept_not_added_beside_it() {
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    let message_id = s.mailbox.message(id).unwrap().message_id.clone();
    assert!(!message_id.is_empty());
    went(&mut s, account, id);

    // A later run lists the copy the server filed in Sent Items: same Message-ID, an id of its own.
    let copy = GraphMessage {
        server: ServerMessage { id: "S1".into(), folder: "F2".into(), change_key: "CK".into(), ..Default::default() },
        message_id: message_id.clone(),
        subject: s.mailbox.message(id).unwrap().subject.clone(),
        from: Address::new("Ada", "ada@example.org"),
        to: vec![Address::new("Zoe", "zoe@example.org")],
        sent: 2_000,
        received: 2_000,
        ..Default::default()
    };
    let page = EwsMessagePage { folder: "F2".into(), messages: vec![copy], afresh: true, last: true, state: "S1".into(), ..Default::default() };
    apply_ews_mail(&mut s, EwsMailResult { pages: vec![page], partial: true, ..piece(account) }).unwrap();

    let same: Vec<_> = s.mailbox.messages.values().filter(|m| m.message_id == message_id).collect();
    assert_eq!(same.len(), 1, "one message, not the kept one and the server's");
    assert_eq!(same[0].id, id, "the one kept here");
    assert_eq!(same[0].server.as_ref().map(|server| server.id.as_str()), Some("S1"), "now the server's by its id");
    assert!(!same[0].draft);
}

/// The page that lists the copy the server filed in Sent Items for `id`.
fn copy_listed(s: &mut Session, account: Id, id: Id) {
    let kept = s.mailbox.message(id).unwrap();
    let copy = GraphMessage {
        server: ServerMessage { id: "S1".into(), folder: "F2".into(), change_key: "CK".into(), ..Default::default() },
        message_id: kept.message_id.clone(),
        subject: kept.subject.clone(),
        from: Address::new("Ada", "ada@example.org"),
        to: vec![Address::new("Zoe", "zoe@example.org")],
        sent: 2_000,
        received: 2_000,
        ..Default::default()
    };
    let page = EwsMessagePage { folder: "F2".into(), messages: vec![copy], afresh: true, last: true, state: "S1".into(), ..Default::default() };
    apply_ews_mail(s, EwsMailResult { pages: vec![page], partial: true, ..piece(account) }).unwrap();
}

#[test]
fn a_message_moved_out_of_sent_items_before_the_servers_copy_is_listed_is_still_the_one_it_is_taken_for() {
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    let message_id = s.mailbox.message(id).unwrap().message_id.clone();
    went(&mut s, account, id);

    // The owner moves it elsewhere (a move clears `sent_here`), then the copy is listed.
    let elsewhere = s.mailbox.folder_of_kind(account, FolderKind::Inbox).unwrap();
    {
        let m = s.mailbox.message_mut(id).unwrap();
        (m.folder, m.sent_here) = (elsewhere, false);
    }
    copy_listed(&mut s, account, id);

    let same: Vec<_> = s.mailbox.messages.values().filter(|m| m.message_id == message_id).collect();
    assert_eq!(same.len(), 1, "no second message in Sent Items, no local-only one left behind");
    assert_eq!((same[0].id, same[0].folder), (id, elsewhere), "the one moved, where it was put");
    assert_eq!(same[0].server.as_ref().map(|server| server.id.as_str()), Some("S1"));
}

#[test]
fn a_reply_sent_signed_is_not_kept_here_in_the_clear() {
    use mailcraft_model::digital_signature::SignatureFormat;
    use mailcraft_model::signing::SigningKey;
    let (mut s, account, original, _) = setup();
    let id = reply_queued(&mut s, original);
    s.mailbox.message_mut(id).unwrap().sign_with =
        Some(SigningKey { format: SignatureFormat::Smime, fingerprint: "AB".repeat(32), label: String::new() });
    assert!(asked(&mut s, account).contains(&id));
    went(&mut s, account, id);

    // Forgotten, as before: the server's copy (the protected one) comes down as the message sent.
    assert!(s.mailbox.message(id).is_none(), "the clear text is not kept");
}

#[test]
fn a_reply_the_server_has_not_taken_waits_in_the_outbox_and_is_offered_again() {
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    // A run that couldn't reach the server answered nothing: the message is where it was, and goes
    // with the next run.
    took(&mut s, account, EwsMailResult { partial: true, ..piece(account) });
    let outbox = s.mailbox.folder_of_kind(account, FolderKind::Outbox).unwrap();
    assert_eq!(s.mailbox.message(id).unwrap().folder, outbox);
    assert!(ews_mail_request(&s, account, false).unwrap().sends.iter().any(|send| send.message == id));
}

/// A message queued without Compose: what goes with it is decided on the copy sent, under its
/// account's settings, never stored on it.
fn queued_elsewhere(s: &mut Session, account: Id, held: bool) -> Id {
    let outbox = s.mailbox.folder_of_kind(account, FolderKind::Outbox).unwrap();
    let m = mailcraft_model::Message {
        account,
        folder: outbox,
        message_id: "answer@example.org".into(),
        from: Address::new("Ada", "ada@example.org"),
        to: vec![Address::new("Zoe", "zoe@example.org")],
        subject: "Accepted: Kickoff".into(),
        read: true,
        held: if held { "held".into() } else { String::new() },
        ..Default::default()
    };
    let id = s.mailbox.add_message(m).unwrap();
    let m = s.mailbox.message(id).unwrap();
    assert!(m.encrypt_with.is_none() && m.sign_with.is_none() && m.encrypt.is_none());
    id
}

/// #2211 review: a meeting answer, or Send Again on a message moved into the Outbox, from an
/// account that always signs went Signed: its clear text is never kept. From an account that
/// does neither, or encrypts only when it can and has no key of the recipient's, it went clear
/// and is kept as any other.
#[test]
fn a_message_queued_without_compose_that_may_have_gone_protected_is_not_kept_in_the_clear() {
    use mailcraft_model::digital_signature::SignatureFormat;
    use mailcraft_model::signing::SigningKey;
    for setting in ["none", "encrypt", "sign"] {
        for send_again in [false, true] {
            let (mut s, account, _, _) = setup();
            {
                let a = s.mailbox.account_mut(account).unwrap();
                match setting {
                    "encrypt" => a.encryption.when_possible = true,
                    "sign" => {
                        a.signing.always = true;
                        a.signing.key = Some(SigningKey { format: SignatureFormat::Smime, fingerprint: "AB".repeat(32), label: String::new() });
                    }
                    _ => {}
                }
            }
            let id = queued_elsewhere(&mut s, account, send_again);
            if send_again {
                s.run("mail.sendAgain", &json!({"id": id})).unwrap();
            }
            assert!(asked(&mut s, account).contains(&id), "{setting} {send_again}");
            went(&mut s, account, id);
            let kept = s.mailbox.message(id).is_some();
            // (Encrypting when possible with no key of the recipient's: it went clear, and is kept.)
            assert_eq!(kept, setting != "sign", "{setting} {send_again}: kept {kept}");
        }
    }
}

/// An Exchange server account that always signs, or one that never does.
fn always_signs(s: &mut Session, account: Id, signs: bool) {
    use mailcraft_model::digital_signature::SignatureFormat;
    use mailcraft_model::signing::SigningKey;
    let a = s.mailbox.account_mut(account).unwrap();
    a.signing.always = signs;
    a.signing.key = Some(SigningKey { format: SignatureFormat::Smime, fingerprint: "AB".repeat(32), label: String::new() });
}

/// #2211 review: what is kept is decided by how the run sent it, not by the account's settings
/// when its answer comes: a message the run signed is not kept in the clear after Always is turned
/// off, one it sent clear is kept after it is turned on, and one no run was asked for here is
/// never kept (not known how it went).
#[test]
fn what_is_kept_is_what_the_run_sent_whatever_the_settings_are_when_its_answer_comes() {
    for signed_then in [true, false] {
        let (mut s, account, _, _) = setup();
        always_signs(&mut s, account, signed_then);
        let id = queued_elsewhere(&mut s, account, false);
        assert!(asked(&mut s, account).contains(&id));
        always_signs(&mut s, account, !signed_then);
        went(&mut s, account, id);
        assert_eq!(s.mailbox.message(id).is_some(), !signed_then, "signed when sent: {signed_then}");
    }
    // Answered with no run asked for here (a host's answer to a request this session never made).
    let (mut s, account, original, _) = setup();
    let id = reply_queued(&mut s, original);
    went(&mut s, account, id);
    assert!(s.mailbox.message(id).is_none(), "not known how it went: not kept");
}

/// #2211 review: a message kept as sent that the owner deletes for good before the server's copy
/// is listed doesn't come back with that copy: the copy is deleted there too.
#[test]
fn a_sent_message_deleted_for_good_before_its_copy_is_listed_does_not_come_back() {
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    let message_id = s.mailbox.message(id).unwrap().message_id.clone();
    went(&mut s, account, id);
    let copy = s.mailbox.message(id).unwrap().clone();
    s.mailbox.remove_message(id).unwrap();
    assert!(s.mailbox.message(id).is_none());

    // The copy, listed in Sent Items, is not brought back: it is deleted on the server.
    let sent = s.mailbox.folder_of_kind(account, FolderKind::Sent).unwrap();
    let page = EwsMessagePage {
        folder: "F2".into(),
        messages: vec![GraphMessage {
            server: ServerMessage { id: "S1".into(), folder: "F2".into(), change_key: "CK".into(), ..Default::default() },
            message_id: message_id.clone(),
            subject: copy.subject.clone(),
            from: Address::new("Ada", "ada@example.org"),
            sent: 2_000,
            received: 2_000,
            ..Default::default()
        }],
        afresh: true,
        last: true,
        state: "S1".into(),
        ..Default::default()
    };
    apply_ews_mail(&mut s, EwsMailResult { pages: vec![page.clone()], partial: true, ..piece(account) }).unwrap();
    assert!(!s.mailbox.messages.values().any(|m| m.message_id == message_id), "the copy doesn't come back");
    assert!(!s.mailbox.messages_in(sent).any(|m| m.message_id == message_id));
    let request = ews_mail_request(&s, account, false).unwrap();
    assert!(
        request.messages.iter().any(|c| matches!(c, mailcraft_model::sync::MessageChange::Delete { id } if id == "S1")),
        "the server's copy is deleted there: {:?}",
        request.messages
    );
    // Once: a later listing of the same id (before the delete has gone up) is not taken again.
    assert!(s.mailbox.sent_copies_unwanted.is_empty());

    // One still in the Outbox (offered to a run, no answer yet), deleted, leaves nothing to
    // delete on the server: nothing says it went.
    let (mut s, account, original, _) = setup();
    let id = reply(&mut s, account, original);
    assert!(s.mailbox.message(id).unwrap().sent_clear);
    s.mailbox.remove_message(id).unwrap();
    assert!(s.mailbox.sent_copies_unwanted.is_empty(), "in the Outbox: nothing says it went");
}

/// What is kept to be deleted when listed is capped: the oldest goes first.
#[test]
fn sent_copies_to_delete_are_capped() {
    let (mut s, account, _, _) = setup();
    let sent = s.mailbox.folder_of_kind(account, FolderKind::Sent).unwrap();
    for n in 0..(mailcraft_model::MAX_SENT_COPIES_UNWANTED + 5) {
        let m = mailcraft_model::Message { account, folder: sent, message_id: format!("m{n}@example.org"), sent_clear: true, ..Default::default() };
        let id = s.mailbox.add_message(m).unwrap();
        s.mailbox.remove_message(id).unwrap();
    }
    assert_eq!(s.mailbox.sent_copies_unwanted.len(), mailcraft_model::MAX_SENT_COPIES_UNWANTED);
    assert_eq!(s.mailbox.sent_copies_unwanted.first().map(|(_, id)| id.as_str()), Some("m5@example.org"));
}
