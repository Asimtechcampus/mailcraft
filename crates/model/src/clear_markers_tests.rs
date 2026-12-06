// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The markers of clear copies a mailbox file keeps looking for (#1116), as a file read in and an
//! account removed leave them (#2432). Every name is invented.

use crate::sync::{ClearMarker, MAX_CLEAR_MARKERS, MAX_MARKER_LEN};
use crate::*;

fn marker(n: usize) -> String {
    format!("mailcraft-draft-ab12cd34ef567890-7-{n:x}")
}

fn kept(account: Id, n: usize) -> ClearMarker {
    ClearMarker { account, marker: marker(n), until: 1_900_000_000, told: false }
}

/// A mailbox with two accounts: the mailbox and both ids.
fn two_accounts() -> (Mailbox, Id, Id) {
    let mut mb = Mailbox::with_local_account("Ada Lovelace", "ada@example.org");
    let ada = mb.accounts[0].id;
    let bob = mb.add_account(Account { email: "bob@example.org".into(), ..Default::default() });
    (mb, ada, bob)
}

fn read_back(mb: &Mailbox) -> Mailbox {
    crate::load_limit::from_json(&serde_json::to_vec(mb).unwrap(), usize::MAX).unwrap()
}

/// A file holding many more markers than adding one ever leaves keeps the newest, as adding them
/// would have, and says it tidied them.
#[test]
fn a_file_with_more_markers_than_the_cap_keeps_the_newest() {
    let (mut mb, ada, _) = two_accounts();
    mb.clear_markers = (0..10_000).map(|n| kept(ada, n)).collect();
    let mut mb = read_back(&mb);
    let fixed = mb.repair();
    assert_eq!(mb.clear_markers.len(), MAX_CLEAR_MARKERS);
    let newest: Vec<String> = (10_000 - MAX_CLEAR_MARKERS..10_000).map(marker).collect();
    assert_eq!(mb.clear_markers.iter().map(|c| c.marker.clone()).collect::<Vec<_>>(), newest);
    assert!(fixed.iter().any(|f| f.contains("clear copies")), "{fixed:?}");
    // (Once tidied, nothing more to say.)
    assert!(!mb.repair().iter().any(|f| f.contains("clear copies")));
}

/// One of an account that isn't here, one not shaped as a marker, and the older of a repeat go
/// first, so that none of them takes a place a marker still looked for needs.
#[test]
fn markers_a_file_shouldnt_hold_go_before_the_cap_is_counted() {
    let (mut mb, ada, bob) = two_accounts();
    let long = "a".repeat(MAX_MARKER_LEN + 1);
    let mut list = vec![
        ClearMarker { account: 9_999, ..kept(ada, 1) },
        ClearMarker { marker: String::new(), ..kept(ada, 2) },
        ClearMarker { marker: "mailcraft draft".into(), ..kept(ada, 3) },
        ClearMarker { marker: long, ..kept(ada, 4) },
        ClearMarker { until: 1, ..kept(bob, 5) },
    ];
    list.extend((100..100 + MAX_CLEAR_MARKERS - 2).map(|n| kept(ada, n)));
    // (The same marker of the same account again, later: this one stays, at the end.)
    list.push(kept(bob, 5));
    // (The same marker of another account is another marker.)
    list.push(kept(ada, 5));
    mb.clear_markers = list;
    let mut mb = read_back(&mb);
    mb.repair();
    assert_eq!(mb.clear_markers.len(), MAX_CLEAR_MARKERS);
    assert!(mb.clear_markers.iter().all(|c| c.account == ada || c.account == bob));
    assert!(mb.clear_markers.iter().all(ClearMarker::well_shaped));
    assert_eq!(mb.clear_markers.iter().filter(|c| c.account == bob).count(), 1);
    assert_eq!(&mb.clear_markers[MAX_CLEAR_MARKERS - 2], &kept(bob, 5));
    assert_eq!(&mb.clear_markers[MAX_CLEAR_MARKERS - 1], &kept(ada, 5));
    assert_eq!(mb.clear_markers[0], kept(ada, 100));
}

/// A list a file holds as adding them leaves it is kept as it is, and nothing is said.
#[test]
fn markers_as_adding_them_leaves_them_stay() {
    let (mut mb, ada, bob) = two_accounts();
    mb.clear_markers = vec![kept(ada, 1), kept(bob, 1), ClearMarker { told: true, ..kept(ada, 2) }];
    let before = mb.clear_markers.clone();
    let mut mb = read_back(&mb);
    let fixed = mb.repair();
    assert_eq!(mb.clear_markers, before);
    assert!(!fixed.iter().any(|f| f.contains("clear copies")), "{fixed:?}");
}

/// Removing an account takes its markers, and those of a shared mailbox opened with it: nothing
/// looks for them again, and they would hold places another account's markers need.
#[test]
fn removing_an_account_takes_its_markers() {
    let (mut mb, ada, bob) = two_accounts();
    let shared = mb.add_account(Account { email: "team@example.org".into(), shared_of: Some(bob), ..Default::default() });
    mb.clear_markers = vec![kept(bob, 1), kept(ada, 1), kept(shared, 1), kept(bob, 2)];
    mb.remove_account(bob).unwrap();
    assert_eq!(mb.clear_markers, vec![kept(ada, 1)]);
}
