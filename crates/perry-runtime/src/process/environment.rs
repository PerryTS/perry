//! Agent-owned native environment state; no managed values cross threads.
use std::cell::RefCell;
use std::sync::{Arc, Mutex, RwLock};

type Entries = Vec<(String, String)>;

#[derive(Clone)]
pub(super) enum Environment {
    Os,
    Private(Arc<Mutex<Entries>>),
}

crate::perry_thread_local! {
    static CURRENT: RefCell<Environment> = const { RefCell::new(Environment::Os) };
}

impl Environment {
    pub(super) fn copied(entries: Entries) -> Self {
        Self::Private(Arc::new(Mutex::new(entries)))
    }

    pub(super) fn entries(&self) -> Entries {
        match self {
            Self::Os => std::env::vars().collect(),
            Self::Private(entries) => entries.lock().unwrap().clone(),
        }
    }

    pub(super) fn install(self) {
        CURRENT.with(|current| *current.borrow_mut() = self);
        super::env_cache::note_write();
    }
}

/// The block of every thread that installed none of its own: the OS block,
/// or, while this image runs as an embedded program (`agent_state`), the
/// program's own block from its configuration.
static IMAGE: RwLock<Option<Arc<Mutex<Entries>>>> = RwLock::new(None);

pub(super) fn install_image(entries: Option<Entries>) {
    *IMAGE.write().unwrap_or_else(|e| e.into_inner()) = entries.map(|e| Arc::new(Mutex::new(e)));
    super::env_cache::note_write();
}

fn image_default() -> Environment {
    if !crate::agent_state::active() {
        return Environment::Os;
    }
    IMAGE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(Environment::Os, |entries| {
            Environment::Private(entries.clone())
        })
}

pub(super) fn current() -> Environment {
    CURRENT.with(|current| match &*current.borrow() {
        Environment::Os => image_default(),
        private => private.clone(),
    })
}

pub(super) fn get(name: &str) -> Option<String> {
    match current() {
        Environment::Os => std::env::var(name).ok(),
        Environment::Private(entries) => entries
            .lock()
            .unwrap()
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone()),
    }
}

pub(super) fn contains(name: &str) -> bool {
    match current() {
        Environment::Os => std::env::var_os(name).is_some(),
        Environment::Private(entries) => entries.lock().unwrap().iter().any(|(key, _)| key == name),
    }
}

/// glibc's `localtime_r` keeps the zone of its first call until `tzset`.
fn zone_changed(name: &str) {
    #[cfg(unix)]
    if name == "TZ" {
        unsafe extern "C" {
            fn tzset();
        }
        unsafe { tzset() };
    }
    #[cfg(not(unix))]
    let _ = name;
}

pub(super) fn set(name: &str, value: &str) {
    match current() {
        Environment::Os => {
            unsafe { std::env::set_var(name, value) };
            zone_changed(name);
        }
        Environment::Private(entries) => {
            let mut entries = entries.lock().unwrap();
            if let Some((_, previous)) = entries.iter_mut().find(|(key, _)| key == name) {
                *previous = value.into();
            } else {
                entries.push((name.into(), value.into()));
            }
        }
    }
    super::env_cache::note_write();
}

pub(super) fn remove(name: &str) {
    match current() {
        Environment::Os => {
            unsafe { std::env::remove_var(name) };
            zone_changed(name);
        }
        Environment::Private(entries) => entries.lock().unwrap().retain(|(key, _)| key != name),
    }
    super::env_cache::note_write();
}
