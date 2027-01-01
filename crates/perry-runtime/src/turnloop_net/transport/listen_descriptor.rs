//! `server.listen({ fd })` of the link route.

use super::*;

crate::perry_thread_local! {
    /// The listeners of this thread's loop on a descriptor of the program.
    static PROGRAM_LISTENERS: std::cell::RefCell<Vec<Handle>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether an open listener of this thread has `fd`.
fn is_adopted(fd: i32) -> bool {
    let held = |handle| {
        with_driver(|driver| match driver.raw_transport(handle) {
            Ok(turnloop::RawTransport::Fd(fd)) => Some(fd),
            _ => None,
        })
        .flatten()
    };
    PROGRAM_LISTENERS.with(|adopted| {
        let mut adopted = adopted.borrow_mut();
        adopted.retain(|&handle| held(handle).is_some());
        adopted.iter().any(|&handle| held(handle) == Some(fd))
    })
}

/// `server.listen({ fd })`: listen on the program's bound stream socket `fd`,
/// of an address or a path, and own it from now on. A standard stream is
/// duplicated, as in [`adopt_descriptor`]. Any other descriptor is refused with
/// `EINVAL` and stays the program's, and one that a server of this thread
/// already owns with `EEXIST`.
///
/// # Safety
/// See [`bind`]. Above 2, nothing else may use or close `fd` after a
/// successful call.
pub unsafe fn listen_descriptor(
    core: *mut TransportCore,
    link: OwnerLink,
    fd: i32,
    backlog: u32,
) -> NetResult<()> {
    use std::os::fd::{BorrowedFd, FromRawFd, OwnedFd};
    let (c, _) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    // SAFETY: F_GETFD only reads the descriptor flags of `fd`.
    if fd < 0 || crate::fs::fd_is_embedded(fd) || unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return Err(errors::from_os(libc::EINVAL, "listen"));
    }
    if is_adopted(fd) {
        return Err(errors::from_os(libc::EEXIST, "listen"));
    }
    // SAFETY: `fd` is open (checked above), and the borrow ends before it is owned.
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    let socket = socket2::SockRef::from(&borrowed);
    if !matches!(socket.r#type(), Ok(socket2::Type::STREAM)) {
        return Err(errors::from_os(libc::EINVAL, "listen"));
    }
    let os_error =
        |e: std::io::Error| errors::from_os(e.raw_os_error().unwrap_or(libc::EIO), "listen");
    socket
        .listen(backlog.min(i32::MAX as u32) as i32)
        .map_err(os_error)?;
    let local = socket.local_addr().ok().and_then(|local| local.as_socket());
    if local.is_some() {
        // An accepted connection takes it from its listener.
        let _ = socket.set_tcp_nodelay(true);
    }
    let owned = if fd <= 2 {
        borrowed.try_clone_to_owned().map_err(os_error)?
    } else {
        // SAFETY: `fd` is open and the caller hands it over.
        unsafe { OwnedFd::from_raw_fd(fd) }
    };
    with_driver(move |driver| {
        let handle = turnloop::Detached::from_listener_fd(owned)
            .and_then(|listener| driver.attach(listener, LINK_NULL))
            .map_err(|e| map_error(e, "listen"))?;
        PROGRAM_LISTENERS.with(|adopted| adopted.borrow_mut().push(handle));
        let mut entry = Entry::new(handle, c.route, true);
        entry.local = local;
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}
