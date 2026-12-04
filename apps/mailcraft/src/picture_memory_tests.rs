// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! With keeping pictures turned off (#1346), the host reads and writes no picture cache.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

#[test]
fn memory_only_gives_no_cache_and_nothing_is_written() {
    let dir = std::env::temp_dir().join(format!("mailcraft-memonly-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let kept = Some(Cache::at(dir.join(FOLDER)));
    let flag = AtomicBool::new(false);
    assert!(unless_memory_only(&kept, &flag).is_some());
    flag.store(true, Ordering::Relaxed);
    let cache = unless_memory_only(&kept, &flag);
    assert!(cache.is_none());
    // A download through it writes nothing (it fails here: no public host to fetch from).
    let _ = picture("https://img.example/a.png", cache.as_ref());
    if let Some(kept) = &kept {
        kept.flush();
    }
    assert!(!dir.exists());
}
