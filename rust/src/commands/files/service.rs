//! `org.freedesktop.FileManager1`, with which other programs ask to show a file in its folder.
use super::window::{self, Place};
use crate::util::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

struct Manager {
    calls: Arc<AtomicU64>,
}

impl Manager {
    fn show(&self, uris: Vec<String>, how: Place) {
        self.calls.fetch_add(1, Relaxed);
        if let Err(e) = window::open(&uris, how) {
            eprintln!("liminal: {e}");
            notify(&tr("Files"), &tr("The folder could not be opened"), &readable(&e));
        }
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl Manager {
    fn show_folders(&self, uris: Vec<String>, _startup_id: String) {
        self.show(uris, Place::Folder);
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: String) {
        self.show(uris, Place::Select);
    }

    fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) {
        self.show(uris, Place::Properties);
    }
}

/// D-Bus starts it when someone calls, and it ends when nobody has called for a while.
pub fn run() -> Res<i32> {
    let calls = Arc::new(AtomicU64::new(0));
    let manager = Manager { calls: calls.clone() };
    let bus = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name("org.freedesktop.FileManager1"))
        .and_then(|b| b.serve_at("/org/freedesktop/FileManager1", manager))
        .and_then(|b| b.build());
    let _bus = bus.map_err(|e| format!("D-Bus: {e}"))?;
    let mut seen = u64::MAX;
    while seen != calls.load(Relaxed) {
        seen = calls.load(Relaxed);
        std::thread::sleep(Duration::from_secs(30));
    }
    Ok(0)
}
