// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use mailcraft_engine::Session;
use mailcraft_model::sync::Tokens;
use serde_json::json;
use std::sync::{Arc, Mutex};

type Jobs = Arc<Mutex<Vec<(Access, Sender<Renewal>)>>>;
fn app() -> (MailApp, Id, Id, Jobs) {
    let mut app = MailApp::new(Session::empty(), crate::Services::default());
    let a = app.execute("account.add", json!({"email":"first@example.org","kind":"microsoft"})).unwrap()["id"].as_u64().unwrap();
    let b = app.execute("account.add", json!({"email":"second@example.org","kind":"microsoft"})).unwrap()["id"].as_u64().unwrap();
    for (id, refresh) in [(a, "first-refresh"), (b, "second-refresh")] {
        app.seed_graph_token(id, Tokens { refresh: refresh.into(), ..Default::default() });
    }
    let jobs: Jobs = Default::default();
    let capture = jobs.clone();
    app.services.graph_mail_access = Some(Box::new(move |access| {
        let (tx, rx) = mpsc::channel();
        capture.lock().unwrap().push((access, tx));
        rx
    }));
    (app, a, b, jobs)
}

fn renew(jobs: &Jobs, expected: &str, email: &str, access: &str, rotated: &str) {
    let (a, tx) = jobs.lock().unwrap().remove(0);
    assert!(matches!(a, Access::Renew { refresh, .. } if refresh == expected));
    tx.send(Renewal {
        tokens: Some(Tokens {
            access: access.into(),
            refresh: rotated.into(),
            email: email.into(),
            expires_at: mailcraft_time::now() + 3600,
            granted_scope: "Mail.ReadWrite".into(),
            ..Default::default()
        }),
        ..Default::default()
    })
    .unwrap();
}

fn request(app: &mut MailApp, account: Id) -> Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    app.request_graph_mail_access(account, tx);
    rx
}

#[test]
fn expired_access_is_renewed_once_and_reused_without_send_receive() {
    let (mut app, a, b, jobs) = app();
    let one = request(&mut app, a);
    let two = request(&mut app, a);
    let other = request(&mut app, b);
    assert_eq!(jobs.lock().unwrap().len(), 1);
    assert!(app.calendar_job_for(a));
    renew(&jobs, "first-refresh", "first@example.org", "first-access", "rotated-first");
    app.drive_server_search();
    assert_eq!(one.try_recv().unwrap().unwrap(), "first-access");
    assert_eq!(two.try_recv().unwrap().unwrap(), "first-access");
    assert_eq!(jobs.lock().unwrap().len(), 1);
    renew(&jobs, "second-refresh", "second@example.org", "second-access", "rotated-second");
    app.drive_server_search();
    assert_eq!(other.try_recv().unwrap().unwrap(), "second-access");
    assert_eq!(request(&mut app, a).try_recv().unwrap().unwrap(), "first-access");
    assert_eq!(app.tokens[&a].refresh, "rotated-first");
    assert!(jobs.lock().unwrap().is_empty());
    assert!(!app.syncing());
}

#[test]
fn foreign_or_stale_renewal_never_authorizes_a_read() {
    let (mut app, a, _, jobs) = app();
    let one = request(&mut app, a);
    renew(&jobs, "first-refresh", "foreign@example.org", "foreign-access", "foreign-refresh");
    app.drive_server_search();
    assert!(one.try_recv().unwrap().is_err());
    assert!(app.search_token(a).is_none());
    let two = request(&mut app, a);
    app.seed_graph_token(a, Tokens { refresh: "new-sign-in".into(), ..Default::default() });
    renew(&jobs, "first-refresh", "first@example.org", "old-access", "old-refresh");
    app.drive_server_search();
    assert!(two.try_recv().unwrap().is_err());
    assert_eq!(app.tokens[&a].refresh, "new-sign-in");
}

#[test]
fn offline_and_missing_permission_refuse_without_repeating_the_renewal() {
    let (mut app, a, _, jobs) = app();
    app.session.prefs.offline = true;
    assert!(request(&mut app, a).try_recv().unwrap().is_err());
    assert!(jobs.lock().unwrap().is_empty());
    app.session.prefs.offline = false;
    let one = request(&mut app, a);
    let (_, tx) = jobs.lock().unwrap().remove(0);
    tx.send(Renewal { consent_needed: true, ..Default::default() }).unwrap();
    app.drive_server_search();
    assert!(one.try_recv().unwrap().unwrap_err().contains("consent"));
    app.drive_server_search();
    assert!(jobs.lock().unwrap().is_empty());
}

#[test]
fn remembered_sign_in_renews_during_an_unrelated_imap_download() {
    let (mut app, a, _, jobs) = app();
    app.tokens.clear();
    app.graph_tokens.clear();
    app.ui.remember_sign_in = true;
    let key = MailApp::secret_key("refresh", app.session.mailbox.account(a).unwrap());
    app.secret_cache.insert(key, "remembered-refresh".into());
    let (_tx, rx) = mpsc::channel();
    app.sync_rx = Some(crate::MailRun::Imap { account: 900, opening: app.session.openings(), rx });
    let answer = request(&mut app, a);
    renew(&jobs, "remembered-refresh", "first@example.org", "fresh-access", "new-refresh");
    app.drive_server_search();
    assert_eq!(answer.try_recv().unwrap().unwrap(), "fresh-access");
    assert!(matches!(app.sync_rx, Some(crate::MailRun::Imap { account: 900, .. })));
}

#[test]
fn a_native_graph_job_keeps_precedence_and_no_stale_result_survives_replacement() {
    let (mut app, a, _, jobs) = app();
    let (_tx, rx) = mpsc::channel();
    app.graph_rx = Some((a, true, false, app.session.openings(), rx));
    let answer = request(&mut app, a);
    assert!(jobs.lock().unwrap().is_empty());
    app.graph_rx = None;
    app.drive_server_search();
    assert_eq!(jobs.lock().unwrap().len(), 1);
    app.server_searching = Default::default();
    let (_, tx) = jobs.lock().unwrap().remove(0);
    assert!(tx.send(Renewal::default()).is_err());
    assert!(answer.try_recv().is_err());
    assert!(app.search_token(a).is_none());
}
