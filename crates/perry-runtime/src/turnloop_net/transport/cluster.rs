//! The cluster worker's listen: a listener descriptor the primary hands over.

use super::*;

/// Attach this worker's descriptor and arm acceptance before publishing the
/// handle. RR receives connected sockets on the listener's private channel.
pub(crate) unsafe fn cluster_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    explicit_host: bool,
    backlog: u32,
) -> NetResult<crate::cluster_sched::indexed::Registration> {
    let (c, name) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    use crate::cluster_sched::indexed::ListenerDescriptor;
    let (registration, descriptor, local) =
        crate::cluster_sched::indexed::Registration::open(addr, explicit_host, backlog)
            .map_err(|e| errors::from_os(e.raw_os_error().unwrap_or(libc::EIO), "listen"))?;
    let result = with_driver(|driver| {
        let (detached, rr) = match descriptor {
            ListenerDescriptor::ListeningSocket(fd) => {
                (turnloop::Detached::from_listener_fd(fd), false)
            }
            ListenerDescriptor::AcceptedSocketChannel(fd) => {
                (turnloop::Detached::from_fd(fd), true)
            }
        };
        let detached = detached.map_err(|e| map_error(e, "listen"))?;
        let handle = driver
            .attach(detached, name.token(OP_ACCEPT))
            .map_err(|e| map_error(e, "listen"))?;
        let accept = if rr {
            driver.recv_handle(handle, name.token(OP_ACCEPT))
        } else {
            driver.accept_start(handle, name.token(OP_ACCEPT))
        };
        let op = match accept {
            Ok(op) => op,
            Err(error) => {
                let _ = driver.close(handle, LINK_NULL);
                return Err(map_error(error, "accept"));
            }
        };
        let mut entry = Entry::new(handle, c.route, true);
        entry.local = Some(local);
        entry.accept_op = Some(op);
        census::note_submit(OP_ACCEPT);
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()));
    match result {
        Ok(()) => Ok(registration),
        Err(error) => {
            registration.release();
            Err(error)
        }
    }
}
