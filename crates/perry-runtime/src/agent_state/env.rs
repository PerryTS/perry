//! `process.env` of an embedded program.
//!
//! The environment blocks are `process::environment`'s: one per JS agent, the
//! OS block by default, a private copy for each `worker_threads` Worker. An
//! embedded program's image gets one more private block, filled from its
//! configuration; it is the default of every thread of the image that installed
//! none of its own (the program's main agent, the blocking pool, reactors), so
//! no thread of the program reads or writes the host's environment block.
//!
//! The `std_*` functions mirror `std::env` for the runtime's own reads of
//! program-visible variables (`TZ`, `LANG`, `NODE_DEBUG`, colors, proxies):
//! the process block in a stock executable, exactly as before, and the
//! agent's block in an embedded program.

use std::env::VarError;
use std::ffi::{OsStr, OsString};

/// `KEY=VALUE` (a leading `=` belongs to the name, as in Windows' per-drive
/// `=C:=C:\x` entries); `None` without a `=` or with an empty name.
pub(crate) fn split_entry(entry: &str) -> Option<(String, String)> {
    let search_from = usize::from(entry.starts_with('='));
    let eq = entry[search_from..].find('=')? + search_from;
    if eq == 0 {
        return None;
    }
    Some((entry[..eq].to_string(), entry[eq + 1..].to_string()))
}

pub(super) fn install_primary(vars: Vec<(String, String)>) {
    crate::process::install_image_environment(Some(vars));
}

pub(super) fn uninstall_primary() {
    crate::process::install_image_environment(None);
}

fn os_name(name: &OsStr) -> String {
    name.to_string_lossy().into_owned()
}

/// The calling agent's value of `name`.
pub fn var(name: &str) -> Option<String> {
    crate::process::effective_environment_var(name)
}

pub fn var_os(name: &str) -> Option<OsString> {
    if !super::active() {
        return std::env::var_os(name);
    }
    var(name).map(Into::into)
}

pub fn set_var(name: &str, value: &str) {
    crate::process::set_effective_environment_var(name, value);
}

pub fn std_var<K: AsRef<OsStr>>(name: K) -> Result<String, VarError> {
    if !super::active() {
        return std::env::var(name);
    }
    var(&os_name(name.as_ref())).ok_or(VarError::NotPresent)
}

pub fn std_var_os<K: AsRef<OsStr>>(name: K) -> Option<OsString> {
    if !super::active() {
        return std::env::var_os(name);
    }
    var(&os_name(name.as_ref())).map(Into::into)
}

pub fn std_vars() -> std::vec::IntoIter<(String, String)> {
    let vars: Vec<(String, String)> = if super::active() {
        crate::process::effective_environment_vars()
    } else {
        std::env::vars_os()
            .map(|(k, v)| (os_name(&k), os_name(&v)))
            .collect()
    };
    vars.into_iter()
}

pub fn std_set_var<K: AsRef<OsStr>, V: AsRef<OsStr>>(name: K, value: V) {
    if !super::active() {
        // SAFETY: as at every stock-executable site this replaces: the
        // runtime sets process variables only during its own startup paths.
        unsafe { std::env::set_var(name, value) };
        crate::process::note_environment_write();
        return;
    }
    set_var(&os_name(name.as_ref()), &os_name(value.as_ref()));
}

pub fn std_remove_var<K: AsRef<OsStr>>(name: K) {
    if !super::active() {
        // SAFETY: see `std_set_var`.
        unsafe { std::env::remove_var(name) };
        crate::process::note_environment_write();
        return;
    }
    crate::process::remove_effective_environment_var(&os_name(name.as_ref()));
}
