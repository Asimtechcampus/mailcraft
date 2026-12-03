// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Messages dragged out of the window, handed to Windows' own drag: the `.eml` files that
//! `MailApp::take_drag_out` wrote are carried by the pointer to wherever they are let go (the
//! desktop, a folder in Explorer). The OLE drag source is the `drag` crate's: it needs `unsafe`,
//! which this program forbids. The call returns when the files are dropped or the drag is
//! cancelled, so the folder they were written in goes then.

use mailcraft_ui_egui::drag_out::Outgoing;

pub fn start(frame: &eframe::Frame, out: Outgoing) {
    let item = drag::DragItem::Files(out.files.clone());
    // No picture: the pointer and the system's own copy label are all that goes along.
    if let Err(e) = drag::start_drag(frame, item, drag::Image::Raw(Vec::new()), |_, _| {}, drag::Options::default()) {
        log::warn!("messages dragged out of the window couldn't be handed to the system: {e}");
    }
    out.remove();
}
