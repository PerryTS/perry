//! Child processes of an embedded agent.
//!
//! Every spawn an embedded agent makes (`spawn`, `exec*`, `fork`, the sync
//! forms) is offered to the host first ([`PerryAgentConfigV1::spawn`]
//! (super::PerryAgentConfigV1)): the host may *claim* it — run it as another
//! in-process agent, say — and hand back a waitable handle, a pid and a token;
//! the runtime then drives the claimed child exactly like an OS child (its
//! stdio are the pipes the runtime created, its exit comes from the wait
//! handle, `kill` goes to the host). A declined spawn runs as an OS process,
//! except a spawn of the agent's own executable (`process.execPath`): in a
//! one-process host that would start a second host, so it fails with a clear
//! error instead.
//!
//! Claiming is implemented on Windows; elsewhere every spawn is declined.
// Claiming a spawn runs through the Windows child path only; a POSIX host
// declines every spawn for now, so the claim half is unused there.
#![cfg_attr(not(windows), allow(dead_code))]

use std::ffi::{c_char, c_void, CString};
use std::io;
use std::sync::Mutex;

/// `spawn` callback results.
pub const PERRY_AGENT_SPAWN_CLAIMED: i32 = 0;
pub const PERRY_AGENT_SPAWN_DECLINED: i32 = 1;

/// One spawn, valid for the duration of the callback.
#[repr(C)]
pub struct PerryAgentSpawnRequestV1 {
    pub struct_size: u32,
    /// 1 when the program is the agent's own executable (`process.execPath`).
    pub is_self: u32,
    /// The program as the runtime would start it (a shell for `shell: true`).
    pub file: *const c_char,
    /// The full argument vector, `argv[0]` included.
    pub argc: usize,
    pub argv: *const *const c_char,
    /// Absolute working directory of the child.
    pub cwd: *const c_char,
    /// The child's complete environment, `KEY=VALUE`.
    pub envc: usize,
    pub envp: *const *const c_char,
    /// The child's descriptors 0..N as OS handles (pipe ends, the null
    /// device, inherited handles); 0 = not open. Owned by the runtime: the
    /// host duplicates what it keeps beyond the call.
    pub stdio_count: usize,
    pub stdio: *const isize,
}

/// What the host fills in when it claims a spawn.
#[repr(C)]
pub struct PerryAgentSpawnResultV1 {
    /// `child.pid`.
    pub pid: u32,
    /// An OS handle that becomes signaled when the child ends (Windows: an
    /// event, thread or process handle). The runtime takes ownership.
    pub wait_handle: isize,
    /// The host's token for this child, passed to `child_exit_code`,
    /// `child_kill` and `child_release`.
    pub child: *mut c_void,
}

fn same_program(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        let norm = |s: &str| s.replace('/', "\\").to_lowercase();
        norm(a) == norm(b)
    } else {
        a == b
    }
}

/// Whether `program` names the agent's own executable: the configured
/// `execPath` (as a path relative to the agent's directory, or its file name
/// for a PATH lookup).
pub fn is_self_program(program: &str) -> bool {
    let Some(exec) = super::exec_path() else {
        return false;
    };
    if program.is_empty() {
        return false;
    }
    let resolved = super::cwd::normalize(&super::os_path_str(program));
    if same_program(&resolved.to_string_lossy(), &exec) {
        return true;
    }
    let bare = !program.contains('/') && !(cfg!(windows) && program.contains('\\'));
    if bare {
        let exec_name = std::path::Path::new(&exec)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let with_ext = |n: &str| {
            if cfg!(windows) && !n.contains('.') {
                format!("{n}.exe")
            } else {
                n.to_string()
            }
        };
        return same_program(&with_ext(program), &exec_name);
    }
    false
}

/// The error a declined spawn of the agent's own executable fails with
/// (`code` ENOTSUP in the child-process error).
pub fn self_spawn_declined(program: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{program}: this program runs as an agent inside its host process; the host did not \
             accept a child process of its own executable"
        ),
    )
}

/// Off Windows: no claiming; a spawn of the agent's own executable fails.
pub fn refuse_unclaimed_self(program: &str) -> io::Result<()> {
    if super::active() && is_self_program(program) {
        return Err(self_spawn_declined(program));
    }
    Ok(())
}

fn cstrings(items: &[String]) -> (Vec<CString>, Vec<*const c_char>) {
    let owned: Vec<CString> = items
        .iter()
        .map(|s| CString::new(s.replace('\0', "")).unwrap_or_default())
        .collect();
    let ptrs = owned.iter().map(|s| s.as_ptr()).collect();
    (owned, ptrs)
}

/// The host's answer to one spawn.
pub(crate) enum HostAnswer {
    Claimed(HostedChild),
    Declined,
}

/// Offer one spawn to the host. `None` handles are passed as 0.
pub(crate) fn offer(
    file: &str,
    argv: &[String],
    cwd: &str,
    env: &[(String, String)],
    stdio: &[isize],
) -> io::Result<HostAnswer> {
    let Some(host) = super::host() else {
        return Ok(HostAnswer::Declined);
    };
    let is_self = is_self_program(file);
    let Some(spawn) = host.spawn else {
        return if is_self {
            Err(self_spawn_declined(file))
        } else {
            Ok(HostAnswer::Declined)
        };
    };
    let file_c = CString::new(file.replace('\0', "")).unwrap_or_default();
    let cwd_c = CString::new(cwd.replace('\0', "")).unwrap_or_default();
    let (_argv_owned, argv_ptrs) = cstrings(argv);
    let env_entries: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let (_env_owned, env_ptrs) = cstrings(&env_entries);
    let request = PerryAgentSpawnRequestV1 {
        struct_size: std::mem::size_of::<PerryAgentSpawnRequestV1>() as u32,
        is_self: u32::from(is_self),
        file: file_c.as_ptr(),
        argc: argv_ptrs.len(),
        argv: argv_ptrs.as_ptr(),
        cwd: cwd_c.as_ptr(),
        envc: env_ptrs.len(),
        envp: env_ptrs.as_ptr(),
        stdio_count: stdio.len(),
        stdio: stdio.as_ptr(),
    };
    let mut result = PerryAgentSpawnResultV1 {
        pid: 0,
        wait_handle: 0,
        child: std::ptr::null_mut(),
    };
    let rc = unsafe { spawn(host.data as *mut c_void, &request, &mut result) };
    match rc {
        PERRY_AGENT_SPAWN_CLAIMED => {
            if result.wait_handle == 0 || result.wait_handle == -1 {
                return Err(io::Error::other(
                    "the embedding host claimed a spawn without a wait handle",
                ));
            }
            Ok(HostAnswer::Claimed(HostedChild::register(
                result.pid,
                result.wait_handle,
                result.child as usize,
            )))
        }
        PERRY_AGENT_SPAWN_DECLINED if is_self => Err(self_spawn_declined(file)),
        PERRY_AGENT_SPAWN_DECLINED => Ok(HostAnswer::Declined),
        code => Err(io::Error::from_raw_os_error(code)),
    }
}

/// Claimed children still referenced by the runtime: `(wait handle, token,
/// pid)`. Kill paths find a child by a duplicate of its wait handle or by
/// its pid.
static HOSTED: Mutex<Vec<(isize, usize, u32)>> = Mutex::new(Vec::new());

/// A child the host claimed.
pub(crate) struct HostedChild {
    pub(crate) wait: isize,
    pub(crate) token: usize,
    pub(crate) pid: u32,
}

impl HostedChild {
    fn register(pid: u32, wait: isize, token: usize) -> Self {
        HOSTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((wait, token, pid));
        HostedChild { wait, token, pid }
    }

    /// The exit code, once the wait handle is signaled.
    pub(crate) fn exit_code(&self) -> i32 {
        let Some(host) = super::host() else {
            return 1;
        };
        host.child_exit_code.map_or(1, |f| unsafe {
            f(host.data as *mut c_void, self.token as *mut c_void)
        })
    }
}

impl Drop for HostedChild {
    fn drop(&mut self) {
        HOSTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&(wait, _, _)| wait != self.wait);
        if let Some(host) = super::host() {
            if let Some(release) = host.child_release {
                unsafe { release(host.data as *mut c_void, self.token as *mut c_void) };
            }
        }
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(
                self.wait as windows_sys::Win32::Foundation::HANDLE,
            );
        }
    }
}

fn host_kill(token: usize, signo: i32) -> bool {
    let Some(host) = super::host() else {
        return false;
    };
    host.child_kill
        .is_some_and(|f| unsafe { f(host.data as *mut c_void, token as *mut c_void, signo) } == 0)
}

#[cfg(windows)]
fn wait_handle_signaled(handle: isize) -> bool {
    unsafe {
        windows_sys::Win32::System::Threading::WaitForSingleObject(
            handle as windows_sys::Win32::Foundation::HANDLE,
            0,
        ) == 0
    }
}

/// Kill (or, for signal 0, probe) the claimed child whose wait handle `handle`
/// duplicates. `None`: `handle` is no claimed child's.
#[cfg(windows)]
pub(crate) fn kill_by_handle(handle: isize, signo: i32) -> Option<bool> {
    // `CompareObjectHandles` (Windows 10+, kernelbase) is resolved at run
    // time: the runtime archive names no import library beyond the ones every
    // Perry link already passes.
    type Compare = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
    static COMPARE: std::sync::OnceLock<Option<Compare>> = std::sync::OnceLock::new();
    let compare = *COMPARE.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name: Vec<u16> = "kernelbase.dll\0".encode_utf16().collect();
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, b"CompareObjectHandles\0".as_ptr())
            .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Compare>(f))
    });
    let same = |a: isize, b: isize| {
        a == b || compare.is_some_and(|f| unsafe { f(a as *mut c_void, b as *mut c_void) } != 0)
    };
    let found = HOSTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|&&(wait, _, _)| same(wait, handle))
        .copied();
    let (wait, token, _) = found?;
    if signo == 0 {
        return Some(!wait_handle_signaled(wait));
    }
    Some(host_kill(token, signo))
}

/// `process.kill(pid, sig)` for a claimed child's pid. `None`: no such child.
pub(crate) fn kill_by_pid(pid: u32, signo: i32) -> Option<bool> {
    let found = HOSTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|&&(_, _, p)| p == pid)
        .copied();
    let (_wait, token, _) = found?;
    if signo == 0 {
        #[cfg(windows)]
        return Some(!wait_handle_signaled(_wait));
        #[cfg(not(windows))]
        return Some(true);
    }
    Some(host_kill(token, signo))
}
