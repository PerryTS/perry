//! Shared listeners on Windows. Every worker gets its own reference to the
//! primary's listening socket. Under SCHED_NONE each of them accepts on it, and
//! the system picks one. Under SCHED_RR only the primary accepts: it sends each
//! connection to one worker, whose reference only keeps its server open.
use super::*;
use crate::child_process::ipc_transport::IpcStream;
use crate::native_payload::OwnerLink;
use crate::turnloop_post::Posted;
use std::net::TcpStream;
use std::os::windows::io::{AsRawHandle, AsRawSocket, FromRawHandle, FromRawSocket};
use std::os::windows::io::{OwnedHandle, OwnedSocket, RawSocket};
use std::sync::Weak;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Networking::WinSock::{
    FD_ACCEPT, FROM_PROTOCOL_INFO, INVALID_SOCKET, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
    WSADATA, WSADuplicateSocketW, WSAEventSelect, WSAPROTOCOL_INFOW, WSASocketW, WSAStartup,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

/// `[tag][u64 request]` and the socket.
const CONNECTION_TAG: u8 = 0xFE;
const CONNECTION_HEADER: usize = 1 + 8;
const SOCKET_LEN: usize = size_of::<WSAPROTOCOL_INFOW>();

/// `header` and what the process `pid` needs to open `socket`, or zeros.
pub(crate) fn socket_frame(
    header: &[u8],
    socket: Option<RawSocket>,
    pid: u32,
) -> io::Result<Vec<u8>> {
    let mut info = WSAPROTOCOL_INFOW::default();
    if let Some(socket) = socket {
        // SAFETY: the caller holds the live socket; `info` is writable.
        if unsafe { WSADuplicateSocketW(socket as usize, pid, &mut info) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // SAFETY: the C struct holds integers only, without padding between them.
    let info = unsafe { std::slice::from_raw_parts((&raw const info).cast::<u8>(), SOCKET_LEN) };
    Ok([header, info].concat())
}

fn open_socket(info: &[u8]) -> io::Result<OwnedSocket> {
    static WINSOCK: std::sync::Once = std::sync::Once::new();
    WINSOCK.call_once(|| {
        // SAFETY: a writable output. The process keeps Winsock to its end.
        unsafe { WSAStartup(0x202, &mut WSADATA::default()) };
    });
    let info: &[u8; SOCKET_LEN] = info.try_into().expect("a whole socket frame");
    // SAFETY: `socket_frame` in the primary wrote these bytes for this process.
    let socket = unsafe {
        let info = info.as_ptr().cast::<WSAPROTOCOL_INFOW>().read_unaligned();
        WSASocketW(
            FROM_PROTOCOL_INFO,
            FROM_PROTOCOL_INFO,
            FROM_PROTOCOL_INFO,
            &info,
            0,
            WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if socket == INVALID_SOCKET {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call gave this process its own reference to the socket.
    Ok(unsafe { OwnedSocket::from_raw_socket(socket as RawSocket) })
}

// ---------------------------------------------------------------------------
// Worker side
// ---------------------------------------------------------------------------

/// The listener that the primary accepts for, until it closes.
pub(crate) type Target = Mutex<Option<(OwnerLink, turnloop::Handle)>>;

/// The targets that the IPC thread delivers to, by request.
type Targets = HashMap<u64, Weak<Target>>;

impl Registration {
    /// Deliver the connections of this listen to `listener`, owned by `link`.
    pub(crate) fn receive_for(
        &mut self,
        target: Arc<Target>,
        link: OwnerLink,
        listener: turnloop::Handle,
    ) {
        *target.lock().unwrap() = Some((link, listener));
        self.target = Some(target);
    }
}

struct Connection {
    target: Arc<Target>,
    socket: OwnedSocket,
}

/// Runs on the loop of the agent that listens.
extern "C" fn deliver(ctx: *mut std::ffi::c_void) {
    // SAFETY: `receive_connection` posted this box, and a job runs once.
    let Connection { target, socket } = *unsafe { Box::from_raw(ctx.cast::<Connection>()) };
    // A connection for a listener that closed meanwhile is closed here.
    let listener = *target.lock().unwrap();
    if let Some((link, listener)) = listener {
        // SAFETY: the registration clears the target before its payload goes,
        // and that payload keeps the link's cell.
        unsafe { crate::turnloop_net::transport::cluster_connection(link, listener, socket) };
    }
}

fn receive_connection(frame: &[u8], targets: &Targets) {
    let request = u64::from_be_bytes(frame[1..CONNECTION_HEADER].try_into().unwrap());
    let Ok(socket) = open_socket(&frame[CONNECTION_HEADER..]) else {
        return;
    };
    let Some(target) = targets.get(&request).and_then(Weak::upgrade) else {
        return;
    };
    let ctx = Box::into_raw(Box::new(Connection { target, socket })).cast();
    loop {
        // SAFETY: the box is `Send`, and stays ours until a post consumes it.
        match unsafe { crate::turnloop_post::post(deliver, ctx) } {
            posted if posted.consumed() => return,
            Posted::Again => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                // SAFETY: the refused post left the box to us.
                drop(unsafe { Box::from_raw(ctx.cast::<Connection>()) });
                return;
            }
        }
    }
}

fn receive_listener(frame: &[u8], targets: &mut Targets) {
    let request = u64::from_be_bytes(frame[1..9].try_into().unwrap());
    let mut port = i32::from_be_bytes(frame[9..13].try_into().unwrap());
    let mut descriptor = None;
    if port >= 0 {
        match open_socket(&frame[LISTENER_REPLY_LEN..]) {
            Ok(socket) if frame[13] == 1 => {
                let target = Arc::new(Target::default());
                targets.retain(|_, target| target.strong_count() > 0);
                targets.insert(request, Arc::downgrade(&target));
                descriptor = Some(ListenerDescriptor::AcceptedSocketChannel(socket, target));
            }
            Ok(socket) => descriptor = Some(ListenerDescriptor::ListeningSocket(socket)),
            Err(error) => port = -error.raw_os_error().unwrap_or(PROTOCOL_ERROR),
        }
    }
    answer_query(&request.to_string(), Reply { port, descriptor });
}

/// The length of the first frame, once all of it is there. No other frame
/// starts with a tag: JSON is text, and an advanced frame starts with its length.
fn frame_len(bytes: &[u8], advanced: bool) -> Option<usize> {
    let len = match *bytes.first()? {
        LISTENER_REPLY_TAG => LISTENER_REPLY_LEN + SOCKET_LEN,
        CONNECTION_TAG => CONNECTION_HEADER + SOCKET_LEN,
        _ if advanced => 4 + u32::from_be_bytes(*bytes.first_chunk()?) as usize,
        _ => bytes.iter().position(|&b| b == b'\n')? + 1,
    };
    (bytes.len() >= len).then_some(len)
}

/// The IPC read loop of a cluster worker: it takes the primary's sockets out of
/// the stream and hands every message to its callback.
pub(crate) fn worker_recv_loop(
    mut stream: IpcStream,
    advanced: bool,
    on_message: impl Fn(String),
    on_advanced: impl Fn(Vec<u8>),
    on_closed: impl FnOnce(),
) {
    let mut targets = Targets::new();
    let mut received = Vec::new();
    let mut chunk = [0u8; 8192];
    while let Ok(n @ 1..) = stream.read(&mut chunk) {
        received.extend_from_slice(&chunk[..n]);
        let mut pos = 0;
        while let Some(len) = frame_len(&received[pos..], advanced) {
            let frame = &received[pos..pos + len];
            match frame[0] {
                LISTENER_REPLY_TAG => receive_listener(frame, &mut targets),
                CONNECTION_TAG => receive_connection(frame, &targets),
                _ if advanced => on_advanced(frame[4..].to_vec()),
                _ => {
                    if let Ok(line) = std::str::from_utf8(&frame[..len - 1])
                        && !line.is_empty()
                    {
                        on_message(line.to_string());
                    }
                }
            }
            pos += len;
        }
        received.drain(..pos);
    }
    fail_pending_queries();
    on_closed();
}

// ---------------------------------------------------------------------------
// Primary side
// ---------------------------------------------------------------------------

/// The worker and the request of each listen, the next one to serve first.
type Members = Arc<Mutex<VecDeque<(u64, u64)>>>;

pub(in crate::cluster_sched) struct Group {
    pub(super) listener: TcpListener,
    members: Members,
    accept: Option<Accept>,
}

/// The thread that accepts for the workers.
struct Accept {
    /// There is a connection, or a new worker for one that waits.
    ready: Arc<OwnedHandle>,
    /// The thread ends.
    stop: Arc<OwnedHandle>,
    thread: JoinHandle<()>,
}

/// An event that one wait consumes.
fn new_event() -> io::Result<OwnedHandle> {
    // SAFETY: no name and default security.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(event) })
}

/// Set `event` when `socket` has one of `events`. The socket never blocks from then on.
fn select(socket: RawSocket, event: HANDLE, events: u32) -> io::Result<()> {
    // SAFETY: the caller holds the socket and the event, or passes no event.
    match unsafe { WSAEventSelect(socket as usize, event as isize, events as i32) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Group {
    pub(super) fn bind(
        addr: SocketAddr,
        backlog: u32,
        ipv6_only: bool,
        rr: bool,
    ) -> io::Result<Self> {
        let socket = crate::turnloop_net::listening_socket(addr, backlog, ipv6_only, false)?;
        let mut group = Self {
            listener: socket.into(),
            members: Members::default(),
            accept: None,
        };
        if rr {
            let (ready, stop) = (Arc::new(new_event()?), Arc::new(new_event()?));
            let listener = group.listener.try_clone()?;
            select(listener.as_raw_socket(), ready.as_raw_handle(), FD_ACCEPT)?;
            let members = group.members.clone();
            let events = (ready.clone(), stop.clone());
            let thread = std::thread::Builder::new()
                .name("cluster-accept".into())
                .spawn(move || accept_loop(&listener, &events.0, &events.1, &members))?;
            group.accept = Some(Accept {
                ready,
                stop,
                thread,
            });
        }
        Ok(group)
    }

    /// The listener for the reply, after which [`admit`] makes the worker a member.
    pub(super) fn join(&self, _worker: u64, _request: u64) -> io::Result<TcpListener> {
        self.listener.try_clone()
    }

    fn admit(&self, worker: u64, request: u64) {
        self.members.lock().unwrap().push_back((worker, request));
        if let Some(accept) = &self.accept {
            // SAFETY: a live event.
            unsafe { SetEvent(accept.ready.as_raw_handle()) };
        }
    }

    pub(in crate::cluster_sched) fn remove(&self, worker: u64, request: Option<u64>) -> bool {
        let mut members = self.members.lock().unwrap();
        members.retain(|&(w, r)| w != worker || request.is_some_and(|request| request != r));
        members.is_empty()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(Accept { stop, thread, .. }) = self.accept.take() {
            // SAFETY: a live event.
            unsafe { SetEvent(stop.as_raw_handle()) };
            let _ = thread.join();
        }
    }
}

/// Give the connections of `worker`'s listen to it from now on. Its reply is on
/// the channel first: a worker closes a connection for a listen it does not know.
pub(super) fn admit(worker: u64, request: u64, key: &str) {
    let keys = primary_keys().lock().unwrap();
    if let Some(Binding::Indexed(group)) = keys.get(&format!("listen/{key}")) {
        group.admit(worker, request);
    }
}

fn accept_loop(listener: &TcpListener, ready: &OwnedHandle, stop: &OwnedHandle, members: &Members) {
    let events = [stop.as_raw_handle(), ready.as_raw_handle()];
    // A connection that no worker could take waits for the next one that joins.
    let mut waiting = None;
    // SAFETY: both events live for as long as this call.
    while unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, INFINITE) } == WAIT_OBJECT_0 + 1 {
        while let Some(connection) = waiting.take().or_else(|| accept(listener)) {
            if !hand_over(&connection, members) {
                waiting = Some(connection);
                break;
            }
        }
    }
}

fn accept(listener: &TcpListener) -> Option<TcpStream> {
    loop {
        let (connection, _) = listener.accept().ok()?;
        // It inherited the listener's event.
        if select(connection.as_raw_socket(), std::ptr::null_mut(), 0).is_ok() {
            return Some(connection);
        }
    }
}

/// Give `connection` to the next worker that can take it, and return whether
/// there was one. It then has its own reference, and the primary closes this one.
fn hand_over(connection: &TcpStream, members: &Members) -> bool {
    let mut members = members.lock().unwrap();
    for _ in 0..members.len() {
        members.rotate_left(1);
        let &(worker, request) = members.back().expect("a member was rotated");
        let mut header = [CONNECTION_TAG; CONNECTION_HEADER];
        header[1..].copy_from_slice(&request.to_be_bytes());
        let socket = Some(connection.as_raw_socket());
        if crate::child_process::reactor::cp_ipc_send_socket(worker, &header, socket) {
            return true;
        }
    }
    false
}

pub(super) fn send_reply(
    worker: u64,
    request: u64,
    result: i32,
    listener: Option<&TcpListener>,
    rr: bool,
) -> bool {
    let header = listener_reply(request, result, rr);
    let socket = listener.map(|listener| listener.as_raw_socket());
    crate::child_process::reactor::cp_ipc_send_socket(worker, &header, socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_told_apart_in_both_serializations() {
        let mut header = [CONNECTION_TAG; CONNECTION_HEADER];
        header[1..].copy_from_slice(&7u64.to_be_bytes());
        let socket = socket_frame(&header, None, 0).unwrap();
        assert_eq!(frame_len(&socket, false), Some(socket.len()));
        assert_eq!(frame_len(&socket[..socket.len() - 1], true), None);
        assert_eq!(frame_len(b"{}\n{", false), Some(3));
        assert_eq!(frame_len(b"{}", false), None);
        assert_eq!(frame_len(&[0, 0, 0, 2, 1, 2, 9], true), Some(6));
        assert_eq!(frame_len(&[0, 0, 0], true), None);
    }

    #[test]
    fn a_connection_waits_for_a_worker_that_can_take_it() {
        let group = Group::bind("127.0.0.1:0".parse().unwrap(), 8, false, true).unwrap();
        let mut client = TcpStream::connect(group.listener.local_addr().unwrap()).unwrap();
        let timeout = Duration::from_millis(200);
        client.set_read_timeout(Some(timeout)).unwrap();
        let mut is_open = || {
            let read = client.read(&mut [0]);
            read.is_err_and(|error| error.kind() == io::ErrorKind::TimedOut)
        };
        assert!(is_open(), "closed before a worker joined");
        // No child has this handle, so the send to it fails.
        group.admit(u64::MAX, 1);
        assert!(is_open(), "closed with a worker that cannot take it");
        drop(group);
        assert!(!is_open());
    }

    #[test]
    fn a_described_socket_opens_as_the_same_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let raw = Some(listener.as_raw_socket());
        let frame = socket_frame(&[], raw, std::process::id()).unwrap();
        let addr = listener.local_addr().unwrap();
        // The description is enough: the first reference may be closed.
        drop(listener);
        let opened = TcpListener::from(open_socket(&frame).unwrap());
        assert_eq!(opened.local_addr().unwrap(), addr);
        let client = TcpStream::connect(addr).unwrap();
        assert_eq!(opened.accept().unwrap().1, client.local_addr().unwrap());
    }
}
