//! Windows child ownership shared by std launches and those that need
//! CreateProcessW: std cannot select argv[0] independently, nor pass a
//! descriptor above stderr.
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::{Command, ExitStatus};
pub(super) use windows_sys::Win32::System::Threading::TerminateProcess;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};

use super::{CpStdio, windows_fork};

pub(crate) struct Child {
    process: Process,
    pub(crate) stdin: Option<File>,
    pub(crate) stdout: Option<File>,
    pub(crate) stderr: Option<File>,
    pub(crate) extra: Vec<(usize, File)>,
}

enum Process {
    Std(std::process::Child),
    Native {
        handle: OwnedHandle,
        pid: u32,
    },
    /// Claimed by an embedding host (`agent_state::spawn`): `handle`
    /// duplicates the host's wait handle.
    Hosted {
        handle: OwnedHandle,
        child: crate::agent_state::spawn::HostedChild,
    },
}

impl AsRawHandle for Child {
    fn as_raw_handle(&self) -> RawHandle {
        match &self.process {
            Process::Std(child) => child.as_raw_handle(),
            Process::Native { handle, .. } | Process::Hosted { handle, .. } => {
                handle.as_raw_handle()
            }
        }
    }
}

impl Child {
    pub(crate) fn id(&self) -> u32 {
        match &self.process {
            Process::Std(child) => child.id(),
            Process::Native { pid, .. } => *pid,
            Process::Hosted { child, .. } => child.pid,
        }
    }

    fn native_wait(&self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        let raw = self.as_raw_handle().cast();
        // SAFETY: this child owns the live process handle throughout both calls.
        match unsafe { WaitForSingleObject(raw, timeout) } {
            0 if matches!(self.process, Process::Hosted { .. }) => {
                let Process::Hosted { child, .. } = &self.process else {
                    unreachable!()
                };
                Ok(Some(ExitStatus::from_raw(child.exit_code() as u32)))
            }
            0 => {
                let mut code = 0;
                if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(Some(ExitStatus::from_raw(code)))
                }
            }
            258 => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match &mut self.process {
            Process::Std(child) => child.try_wait(),
            Process::Native { .. } | Process::Hosted { .. } => self.native_wait(0),
        }
    }

    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        drop(self.stdin.take());
        match &mut self.process {
            Process::Std(child) => child.wait(),
            Process::Native { .. } | Process::Hosted { .. } => self
                .native_wait(INFINITE)?
                .ok_or_else(|| io::Error::other("process wait completed without an exit status")),
        }
    }

    pub(crate) fn kill(&mut self) -> io::Result<()> {
        match &mut self.process {
            Process::Std(child) => child.kill(),
            Process::Native { handle, .. } => {
                // SAFETY: the owned process handle cannot be reused during this call.
                if unsafe { TerminateProcess(handle.as_raw_handle().cast(), 1) } == 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            }
            Process::Hosted { handle, .. } => {
                match crate::agent_state::spawn::kill_by_handle(handle.as_raw_handle() as isize, 9)
                {
                    Some(true) => Ok(()),
                    _ => Err(io::Error::from_raw_os_error(5)),
                }
            }
        }
    }
}

pub(super) fn spawn(
    command: &mut Command,
    stdio: &[CpStdio],
    argv0: Option<&str>,
    clear_environment: bool,
    detached: bool,
) -> io::Result<Child> {
    if argv0.is_some() || stdio.len() > 3 {
        let (child, _) =
            windows_fork::spawn(command, stdio, None, argv0, clear_environment, detached)?;
        Ok(from_fork_child(child))
    } else {
        windows_fork::check_sources(stdio)?;
        // An embedded agent offers the spawn to its host first (the argv0
        // arm's `windows_fork::spawn` does the same).
        if let Some((claimed, _)) =
            windows_fork::offer_to_host(command, stdio, None, None, clear_environment)?
        {
            return Ok(from_fork_child(claimed));
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().map(|p| File::from(OwnedHandle::from(p)));
        let stdout = child
            .stdout
            .take()
            .map(|p| File::from(OwnedHandle::from(p)));
        let stderr = child
            .stderr
            .take()
            .map(|p| File::from(OwnedHandle::from(p)));
        Ok(Child {
            process: Process::Std(child),
            stdin,
            stdout,
            stderr,
            extra: Vec::new(),
        })
    }
}

fn from_fork_child(child: windows_fork::WindowsForkChild) -> Child {
    let windows_fork::WindowsForkChild {
        process,
        pid,
        stdin,
        stdout,
        stderr,
        extra,
        hosted,
    } = child;
    let process = match hosted {
        Some(child) => Process::Hosted {
            handle: process,
            child,
        },
        None => Process::Native {
            handle: process,
            pid,
        },
    };
    Child {
        process,
        stdin,
        stdout,
        stderr,
        extra,
    }
}
