// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Microsoft account's folder names as they are kept (#454): cleaned as every name is, here and
//! as the server lists them, so a mailbox kept by an earlier version is cleaned when it is opened
//! without the cleaning going up to the server as a rename, and a folder named with characters
//! that show nothing is still one.

use mailcraft_model::Message;
use serde_json::json;

use super::*;

const ACCOUNT_EMAIL: &str = "owner@example.org";

fn session() -> (Session, Id) {
    let mut s = Session::empty();
    let added = s.run("account.add", &json!({"email": ACCOUNT_EMAIL, "kind": "microsoft"})).unwrap();
    (s, added["id"].as_u64().unwrap())
}

fn folder(id: &str, name: &str) -> GraphFolder {
    GraphFolder { id: id.into(), name: name.into(), kind: FolderKind::Custom, ..Default::default() }
}

fn take(s: &mut Session, account: Id, folders: Vec<GraphFolder>) {
    let listing = Some(FolderListing { folders, complete: true });
    apply_graph_mail(s, GraphMailResult { account, email: ACCOUNT_EMAIL.into(), listing, ..Default::default() }).unwrap();
}

/// The listing an earlier version kept of `account`'s folders: the names whole.
fn kept_by_an_earlier_version(s: &mut Session, account: Id, names: &[(&str, &str)]) {
    for (id, name) in names {
        let folder = s.mailbox.alloc_id();
        s.mailbox.folders.push(Folder {
            id: folder,
            account,
            name: (*name).into(),
            server: Some(ServerFolder { id: (*id).into(), name: (*name).into(), ..Default::default() }),
            ..Default::default()
        });
    }
}

#[test]
fn a_mailbox_kept_by_an_earlier_version_sends_no_rename_when_it_is_opened() {
    let (mut s, account) = session();
    kept_by_an_earlier_version(&mut s, account, &[("tp", "Team  Projects"), ("zw", "\u{200b}"), ("lb", "Line\u{200f} two")]);
    s.mailbox.repair();
    assert_eq!(graph_mail_request(&s, account).unwrap().changes, []);
    // The server's list, as it says the same names again, changes nothing either.
    take(&mut s, account, vec![folder("tp", "Team  Projects"), folder("zw", "\u{200b}"), folder("lb", "Line\u{200f} two")]);
    assert_eq!(graph_mail_request(&s, account).unwrap().changes, []);
    let name = |id: &str| s.mailbox.folder_by_server(account, id).and_then(|f| s.mailbox.folder(f)).map(|f| f.name.clone());
    assert_eq!((name("tp"), name("zw"), name("lb")), (Some("Team Projects".into()), Some("Folder".into()), Some("Line two".into())));
}

#[test]
fn a_listing_cleans_the_names_and_a_rename_here_still_goes() {
    let (mut s, account) = session();
    take(&mut s, account, vec![folder("tp", "Team\n  Projects"), folder("zw", "\u{200b}\u{3164}")]);
    let tp = s.mailbox.folder_by_server(account, "tp").unwrap();
    let zw = s.mailbox.folder_by_server(account, "zw").unwrap();
    assert_eq!(s.mailbox.folder(tp).map(|f| f.name.as_str()), Some("Team Projects"));
    // A folder of characters that show nothing is one, with its mail: the list is whole with it.
    s.mailbox.add_message(Message { folder: zw, subject: "Kept".into(), ..Default::default() }).unwrap();
    take(&mut s, account, vec![folder("tp", "Team\n  Projects"), folder("zw", "\u{200b}\u{3164}")]);
    assert!(s.mailbox.folder(zw).is_some() && s.mailbox.messages.values().any(|m| m.folder == zw));
    s.run("folder.rename", &json!({"id": tp, "name": "Team\tProjects  2026"})).unwrap();
    assert_eq!(
        graph_mail_request(&s, account).unwrap().changes,
        [FolderChange::Rename { folder: tp, id: "tp".into(), name: "Team Projects 2026".into() }]
    );
}
