//! Indexed shared listeners. The primary keeps a bound listening socket for
//! each live protocol key. An RR worker receives a private descriptor channel,
//! a NONE worker receives a duplicate of the listening socket itself.
use super::*;
use crate::cluster::listen_index::ListenIndex;
#[cfg(unix)]
use std::io::Write;
use std::io::{self, Read};
use std::net::{SocketAddr, TcpListener};
#[cfg(unix)]
use std::os::fd::{AsFd, OwnedFd as Descriptor};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use std::os::windows::io::OwnedSocket as Descriptor;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;

#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
pub(super) use windows::Group;
#[cfg(windows)]
use windows::send_reply;

/// The primary identifies the descriptor it sent in the same IPC frame.
pub(crate) enum ListenerDescriptor {
    ListeningSocket(Descriptor),
    /// Connections come on this channel.
    #[cfg(unix)]
    AcceptedSocketChannel(Descriptor),
    /// Connections come on the IPC channel, for this target. The socket is the
    /// listener, which the worker only holds.
    #[cfg(windows)]
    AcceptedSocketChannel(Descriptor, Arc<windows::Target>),
}

#[cfg(unix)]
const PROTOCOL_ERROR: i32 = libc::EPROTO;
#[cfg(windows)]
const PROTOCOL_ERROR: i32 = windows_sys::Win32::Networking::WinSock::WSAEOPNOTSUPP;

pub(crate) struct Registration {
    index: ListenIndex,
    request: u64,
    #[cfg(windows)]
    target: Option<Arc<windows::Target>>,
}

impl Registration {
    pub(crate) fn open(
        addr: SocketAddr,
        explicit_host: bool,
        backlog: u32,
        ipv6_only: bool,
    ) -> io::Result<(Self, ListenerDescriptor, SocketAddr)> {
        // Node queries with null address and addressType 4 for an omitted
        // host, even when the primary binds the IPv6 wildcard.
        let host = if explicit_host {
            addr.ip().to_string()
        } else {
            String::new()
        };
        let family = if explicit_host && addr.is_ipv6() {
            6
        } else {
            4
        };
        let index = ListenIndex::acquire(&host, i32::from(addr.port()), family, None);
        let token = Self {
            index,
            request: worker_state().next_request.fetch_add(1, Ordering::Relaxed),
            #[cfg(windows)]
            target: None,
        };
        let req = token.request;
        let key = token.index.registration_key();
        let message = format!(
            r#"{{"cmd":"NODE_CLUSTER","act":"queryListener","request":"{req}","key":"{key}","address":"{addr}","backlog":{backlog},"ipv6Only":{ipv6_only}}}"#,
            ipv6_only = i32::from(ipv6_only)
        );
        let answer = round_trip(&req.to_string(), &message);
        match answer {
            Ok(Reply {
                port,
                descriptor: Some(fd),
            }) if port >= 0 => Ok((token, fd, SocketAddr::new(addr.ip(), port as u16))),
            result => {
                token.release();
                let errno = match result {
                    Ok(reply) if reply.port < 0 => -reply.port,
                    Err(error) => return Err(error),
                    _ => PROTOCOL_ERROR,
                };
                Err(io::Error::from_raw_os_error(errno))
            }
        }
    }

    /// No more connections come to this listen. Memory only.
    pub(crate) fn forget(&self) {
        #[cfg(windows)]
        if let Some(target) = &self.target {
            *target.lock().unwrap() = None;
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.index.key_capacity()
    }

    pub(crate) fn release(self) {
        self.forget();
        let key = self.index.registration_key();
        let request = self.request;
        let message = format!(
            r#"{{"cmd":"NODE_CLUSTER","act":"closeListener","key":"{key}","request":"{request}"}}"#
        );
        crate::process::ipc::process_ipc_send_raw_json(&message);
        self.index.release();
    }
}

#[cfg(unix)]
struct Member {
    worker: u64,
    request: u64,
    channel: Option<Arc<UnixStream>>,
}

#[cfg(unix)]
pub(super) struct Group {
    listener: TcpListener,
    members: Arc<Mutex<VecDeque<Member>>>,
    /// Closing this socket wakes the accept thread, even with no new traffic.
    stop: Option<UnixStream>,
    accept: Option<JoinHandle<()>>,
}

#[cfg(unix)]
impl Group {
    fn bind(addr: SocketAddr, backlog: u32, ipv6_only: bool, rr: bool) -> io::Result<Self> {
        use socket2::{Domain, Protocol, Socket, Type};
        let sock = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
        if ipv6_only && addr.is_ipv6() {
            sock.set_only_v6(true)?;
        }
        sock.set_reuse_address(true)?;
        sock.bind(&addr.into())?;
        sock.listen(backlog as i32)?;
        sock.set_nonblocking(true)?;
        let listener = TcpListener::from(sock);
        let members = Arc::new(Mutex::new(VecDeque::new()));
        let mut group = Self {
            listener,
            members,
            stop: None,
            accept: None,
        };
        if rr {
            let (stop, wake) = UnixStream::pair()?;
            stop.set_nonblocking(true)?;
            let listener = group.listener.try_clone()?;
            let members = group.members.clone();
            group.accept = Some(
                std::thread::Builder::new()
                    .name("cluster-accept".into())
                    .spawn(move || accept_loop(listener, wake, members))?,
            );
            group.stop = Some(stop);
        }
        Ok(group)
    }

    fn join(&self, worker: u64, request: u64) -> io::Result<Descriptor> {
        let (channel, descriptor) = if self.accept.is_some() {
            let (primary, child) = UnixStream::pair()?;
            (Some(Arc::new(primary)), Descriptor::from(child))
        } else {
            (None, self.listener.as_fd().try_clone_to_owned()?)
        };
        self.members.lock().unwrap().push_back(Member {
            worker,
            request,
            channel,
        });
        self.wake_accept();
        Ok(descriptor)
    }

    fn wake_accept(&self) {
        if let Some(mut wake) = self.stop.as_ref() {
            // A full wake buffer already has a notification outstanding.
            let _ = wake.write(&[1]);
        }
    }

    pub(super) fn remove(&self, worker: u64, request: Option<u64>) -> bool {
        let mut members = self.members.lock().unwrap();
        members.retain(|member| {
            member.worker != worker || request.is_some_and(|r| r != member.request)
        });
        let empty = members.is_empty();
        drop(members);
        self.wake_accept();
        empty
    }
}

#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.accept.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(unix)]
fn accept_loop(listener: TcpListener, mut wake: UnixStream, members: Arc<Mutex<VecDeque<Member>>>) {
    let mut pending = None;
    let mut poll = Vec::new();
    let mut channels = Vec::new();
    loop {
        poll.clear();
        channels.clear();
        poll.push(libc::pollfd {
            fd: wake.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        {
            let members = members.lock().unwrap();
            if pending.is_some() {
                // Pin endpoints across poll only when waiting for backpressure.
                // The main thread can unregister or replace one during the wait.
                channels.extend(members.iter().filter_map(|member| member.channel.clone()));
                poll.extend(channels.iter().map(|channel| libc::pollfd {
                    fd: channel.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                }));
            } else if members.iter().any(|member| member.channel.is_some()) {
                poll.push(libc::pollfd {
                    fd: listener.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
        }
        // SAFETY: the vector has poll.len() initialized records and every
        // borrowed descriptor has an owner for the duration of this call.
        if unsafe { libc::poll(poll.as_mut_ptr(), poll.len() as _, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if poll[0].revents != 0 {
            match wake.read(&mut [0; 128]) {
                Ok(0) => return,
                Ok(_) => continue,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
        if pending.is_none() {
            let Ok((stream, _)) = listener.accept() else {
                continue;
            };
            pending = Some(stream);
        }
        let stream = pending.as_ref().unwrap();
        let mut members = members.lock().unwrap();
        for _ in 0..members.len() {
            let mut member = members.pop_front().unwrap();
            let delivered = match &member.channel {
                // A stream transfer uses the byte expected by turnloop recv_handle.
                Some(channel) => {
                    match send_rights(channel, &[0x54], stream.as_raw_fd(), libc::MSG_DONTWAIT) {
                        Ok(()) => true,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
                        Err(_) => {
                            member.channel = None;
                            false
                        }
                    }
                }
                None => false,
            };
            members.push_back(member);
            if delivered {
                pending.take();
                break;
            }
        }
    }
}

#[cfg(unix)]
fn send_reply(worker: u64, request: u64, result: i32, fd: Option<&Descriptor>, rr: bool) -> bool {
    let fd = fd.map(|fd| fd.as_raw_fd());
    crate::child_process::reactor::cp_ipc_listener_reply(worker, request, result, fd, rr)
}

pub(crate) fn query(
    worker: u64,
    request: u64,
    key: &str,
    addr: SocketAddr,
    backlog: u32,
    ipv6_only: bool,
    rr: bool,
) {
    use std::collections::hash_map::Entry;
    let registered = (|| -> io::Result<_> {
        let mut keys = primary_keys().lock().unwrap();
        let group = match keys.entry(format!("listen/{key}")) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                entry.insert(Binding::Indexed(Group::bind(addr, backlog, ipv6_only, rr)?))
            }
        };
        #[cfg(unix)]
        let Binding::Indexed(group) = group else {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        };
        #[cfg(windows)]
        let Binding::Indexed(group) = group;
        Ok((
            group.listener.local_addr()?.port(),
            group.join(worker, request)?,
        ))
    })();
    let (result, shared) = match &registered {
        Ok((port, shared)) => (i32::from(*port), Some(shared)),
        Err(error) => (-error.raw_os_error().unwrap_or(PROTOCOL_ERROR), None),
    };
    if send_reply(worker, request, result, shared, rr) && registered.is_ok() {
        #[cfg(windows)]
        windows::admit(worker, request, key);
    } else {
        remove(worker, request, key);
    }
}

pub(crate) fn remove(worker: u64, request: u64, key: &str) {
    let mut keys = primary_keys().lock().unwrap();
    let key = format!("listen/{key}");
    if let Some(Binding::Indexed(group)) = keys.get(&key)
        && group.remove(worker, Some(request))
    {
        keys.remove(&key);
    }
}
