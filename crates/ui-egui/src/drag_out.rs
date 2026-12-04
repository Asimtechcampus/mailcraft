// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Messages dragged out of the window: when the pointer leaves it with the button still down, the
//! messages being dragged are written as `.eml` files in a folder of their own, for the program
//! to hand to the system's drag (`apps/mailcraft/src/drag_out.rs`), which puts them wherever they
//! are let go: the desktop, a folder in Explorer.

use std::path::PathBuf;

use serde_json::json;

use crate::MailApp;
use crate::mail_view::MessageDrag;

/// The most messages one drag out writes: each is written whole before the drag starts.
const MOST: usize = 20;

/// The folder of a drag out. One name for every run, so that what a crash left in it (mail, in the
/// system's temporary folder) is taken away by the next drag out and when the program ends.
fn folder() -> PathBuf {
    std::env::temp_dir().join("mailcraft-drag")
}

/// Takes away what a drag out left behind.
pub fn sweep() {
    let _ = std::fs::remove_dir_all(folder());
}

/// The files of a drag out, in a folder that is the drag's own: [`Outgoing::remove`] takes it away
/// when the drag is over.
pub struct Outgoing {
    pub folder: PathBuf,
    pub files: Vec<PathBuf>,
}

impl Outgoing {
    /// The folder and what is in it, once the system is done with the files.
    pub fn remove(self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Whether the button is down with the pointer gone out of the window (or no longer known to it).
fn pointer_left(ctx: &egui::Context) -> bool {
    let window = ctx.content_rect();
    ctx.input(|i| i.pointer.primary_down() && i.pointer.latest_pos().is_none_or(|p| !window.contains(p)))
}

impl MailApp {
    /// The messages being dragged, written as `.eml` files, once the pointer has left the window:
    /// the drag inside the window ends there (a drop on a folder is over). None while the pointer
    /// is inside, when no message is dragged, or when none could be written. A message that could
    /// not be written (more than [`MOST`], or one `file.exportMessage` refuses) is left out, and the
    /// status bar says so. Every message is written from what this computer keeps of it, as
    /// `file.exportMessage` does for one the server holds no bytes of; none waits for its server.
    pub fn take_drag_out(&mut self, ctx: &egui::Context) -> Option<Outgoing> {
        let ids = egui::DragAndDrop::payload::<MessageDrag>(ctx)?.0.clone();
        if !pointer_left(ctx) {
            return None;
        }
        egui::DragAndDrop::clear_payload(ctx);
        let folder = folder();
        sweep();
        let mut left_out = false;
        let mut files = Vec::new();
        for (n, id) in ids.iter().enumerate() {
            if n >= MOST {
                left_out = true;
                break;
            }
            let Some(message) = self.session.mailbox.message(*id) else { continue };
            // Written at once from what is kept here, never after the server's copy: a message of an
            // Exchange, Microsoft or JMAP account keeps no bytes it came as, and the drag can't wait.
            let name = mailcraft_engine::cmd::file::eml_name(message);
            // A folder for each, so that two messages with one subject keep both names.
            let dir = folder.join(n.to_string());
            if std::fs::create_dir_all(&dir).is_err() {
                left_out = true;
                continue;
            }
            let path = dir.join(name);
            if self.session.run("file.exportMessage", &json!({"id": id, "path": path.to_string_lossy()})).is_ok() {
                files.push(path);
            } else {
                left_out = true;
            }
        }
        if left_out {
            self.status(tl!("Some messages couldn't be dragged out: any beyond the first 20, and those that couldn't be written."));
        }
        if files.is_empty() {
            let _ = std::fs::remove_dir_all(&folder);
            return None;
        }
        Some(Outgoing { folder, files })
    }
}
