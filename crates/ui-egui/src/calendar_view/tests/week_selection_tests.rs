// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;

#[test]
fn drag_week_rows_from_day_view() {
    let mut rig = Rig::sample();
    rig.run("view.day", json!({}));
    let margin = |rig: &Rig, date| rig.day("miniWeek", date).unwrap_or_else(|| panic!("missing week margin for {date:?}")).center();
    let first = d(2026, 10, 25);
    let last = d(2026, 11, 8);
    let (from, to) = (margin(&rig, last), margin(&rig, first));
    rig.drag(from, to);
    assert_eq!(rig.app.session.view.calendar, CalView::Day);
    rig.drop_at(to);
    assert_eq!((rig.app.session.view.calendar, rig.range()), (CalView::Month, (first, d(2026, 11, 14))));
    assert!(rig.day("day", first).unwrap().min.y < rig.day("day", last).unwrap().min.y);
    assert!(rig.day("day", d(2026, 11, 15)).is_none());
    rig.run("view.next", json!({}));
    assert_eq!(rig.range(), (d(2026, 11, 15), d(2026, 12, 5)));
    rig.run("view.previous", json!({}));
    assert_eq!(rig.range(), (first, d(2026, 11, 14)));
    rig.run("view.month", json!({}));
    assert_eq!(rig.range(), (d(2026, 9, 27), d(2026, 10, 31)));

    rig.run("file.options", json!({"weekStart": "mon"}));
    rig.run("view.day", json!({}));
    let (from, to) = (margin(&rig, d(2026, 10, 5)), margin(&rig, d(2026, 11, 23)));
    rig.drag(from, to);
    rig.drop_at(to);
    assert_eq!(rig.range(), (d(2026, 10, 5), d(2026, 11, 15)));
}
