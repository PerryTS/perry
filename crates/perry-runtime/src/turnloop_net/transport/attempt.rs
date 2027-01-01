//! Connect attempts of a link plan: one address at a time, each with an
//! optional attempt timer, reported to the binding as `NET_ATTEMPT` when the
//! plan has more than one address (Node's `internalConnectMultiple`).

use std::net::SocketAddr;

use super::*;

fn attempt_name(c: &TransportCore, link: OwnerLink) -> Name {
    Name::Link {
        route: c.route,
        cell: link.as_raw(),
    }
}

/// Start the timer of the attempt just submitted when addresses remain.
unsafe fn arm_attempt_timer(c: &mut TransportCore, link: OwnerLink) {
    let name = attempt_name(c, link);
    let Some(plan) = c.plan.as_mut() else {
        return;
    };
    let Some(timeout) = plan.attempt_timeout.filter(|_| !plan.remaining.is_empty()) else {
        return;
    };
    // Node's attempt timer keeps the loop alive, even for an unref'd socket.
    let timer = with_driver(|driver| {
        driver
            .timer(driver.now() + timeout, None, name.token(OP_ATTEMPT))
            .ok()
    })
    .flatten();
    if let Some(timer) = timer {
        census::note_timer_create();
        plan.timer = Some(timer);
        hold(link);
    }
}

/// Close the pending attempt's timer; its `Closed` releases its ref.
pub(super) unsafe fn disarm_attempt_timer(c: &mut TransportCore, link: OwnerLink) {
    let name = attempt_name(c, link);
    let Some(timer) = c.plan.as_mut().and_then(|plan| plan.timer.take()) else {
        return;
    };
    let closed = with_driver(|driver| driver.close(timer, name.token(OP_ATTEMPT)).is_ok());
    if closed != Some(true) {
        release(link);
    }
}

/// Report a multi-address plan's attempt to the binding. The sink may run JS
/// that closes or reconnects the socket, so callers re-read the core after.
fn emit_attempt(route: u8, link: OwnerLink, kind: u64, addr: SocketAddr, err: Option<NodeError>) {
    let ip = addr.ip().to_string();
    sink::emit(
        route,
        NetCompletion::attempt(link.as_raw() as i64, kind, &ip, addr.port(), err).linked(),
    );
}

/// Whether `link` still runs the plan `incarnation` names.
unsafe fn plan_is(link: OwnerLink, incarnation: u64) -> bool {
    core_of(link)
        .and_then(|c| c.plan.as_deref())
        .is_some_and(|plan| plan.incarnation == incarnation)
}

pub(super) unsafe fn dispatch_attempt_timer(
    link: OwnerLink,
    handle: Option<Handle>,
    result: OpResult,
) {
    census::note_timer_result(&result);
    match result {
        OpResult::Timer => {
            let Some(c) = core_of(link) else {
                return;
            };
            let current = c
                .plan
                .as_ref()
                .is_some_and(|plan| plan.timer.is_some() && plan.timer == handle);
            if !current {
                // Disarmed before this expiry was dispatched; whoever did so
                // closed the handle.
                return;
            }
            disarm_attempt_timer(c, link);
            abandon_attempt(c, link);
            let route = c.route;
            let Some(plan) = c.plan.as_deref_mut() else {
                return;
            };
            let plan_id = plan.incarnation;
            let Some(addr) = plan.attempt else {
                return;
            };
            #[cfg(windows)]
            let timed_out = 10060; // WSAETIMEDOUT
            #[cfg(not(windows))]
            let timed_out = libc::ETIMEDOUT;
            plan.last_error = Some(crate::event_pump::service_errors::from_os(
                timed_out, "connect",
            ));
            emit_attempt(route, link, sink::NET_ATTEMPT_TIMEOUT, addr, None);
            if plan_is(link, plan_id) {
                attempt_next_address(link);
            }
        }
        OpResult::Closed => release(link),
        _ => {}
    }
}

/// Detach a racing connect's attempt before it is reported failed or timed
/// out, as Node's `internalConnectMultiple` replaces the handle: a listener
/// that destroys the socket then cancels nothing, and the next attempt starts
/// at once. The handle's own late completions no longer match the core; its
/// `Closed` (`OP_ABANDON`) only releases its ref.
unsafe fn abandon_attempt(c: &mut TransportCore, link: OwnerLink) {
    let name = attempt_name(c, link);
    let Some(entry) = c.entry.take() else {
        return;
    };
    if !entry.closing {
        census::note_submit(OP_CLOSE);
        let handle = entry.handle;
        if with_driver(|driver| driver.close(handle, name.token(OP_ABANDON)).is_ok()) == Some(true)
        {
            return;
        }
    }
    release(link);
}

/// One connect attempt: a fresh handle, installed (+1 ref).
pub(super) unsafe fn connect_addr(
    driver: &mut turnloop::Loop,
    c: &mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    nodelay: bool,
) -> NetResult<()> {
    let name = Name::Link {
        route: c.route,
        cell: link.as_raw(),
    };
    let handle = driver
        .tcp_connect(
            addr,
            &TcpOpts {
                nodelay,
                ..TcpOpts::default()
            },
            name.token(OP_CONNECT),
        )
        .map_err(|e| map_error(e, "connect"))?;
    let mut entry = Entry::new(handle, c.route, false);
    entry.peer = Some(addr);
    entry.connecting = true;
    install(driver, c, link, entry);
    Ok(())
}

/// Start the plan's next address, or report its final failure.
pub(super) unsafe fn attempt_next_address(link: OwnerLink) {
    loop {
        let Some(c) = core_of(link) else {
            return;
        };
        let route = c.route;
        let Some(plan) = c.plan.as_deref_mut() else {
            return;
        };
        let plan_id = plan.incarnation;
        let multi = plan.attempt_timeout.is_some();
        let (nodelay, next, last_error) =
            (plan.nodelay, plan.remaining.pop_front(), plan.last_error);
        let Some(addr) = next else {
            c.plan = None;
            c.backlog = Backlog::default();
            let err = last_error.unwrap_or(NodeError {
                code: "ECONNREFUSED",
                errno: 0,
                syscall: "connect",
            });
            sink::emit(
                route,
                NetCompletion::error(link.as_raw() as i64, 0, 0, err, true).linked(),
            );
            return;
        };
        // A later attempt gets a fresh handle, which an earlier `unref()` did
        // not reach (Node's `kReinitializeHandle`).
        let reinitialize = multi && plan.attempt.is_some();
        plan.attempt = Some(addr);
        if multi {
            let allowed = sink::attempt_allowed(route, link.as_raw() as i64, addr, true);
            if !plan_is(link, plan_id) {
                return;
            }
            if !allowed {
                continue;
            }
        }
        let Some(c) = core_of(link) else {
            return;
        };
        if reinitialize {
            c.referenced = true;
        }
        let submitted = with_driver(|driver| connect_addr(driver, c, link, addr, nodelay))
            .unwrap_or_else(|| Err(no_loop()));
        match submitted {
            Ok(()) => {
                arm_attempt_timer(c, link);
                return;
            }
            Err(err) => {
                // Submission itself failed: record it and try the next one.
                if let Some(plan) = c.plan.as_mut() {
                    plan.last_error = Some(err);
                }
                if multi {
                    emit_attempt(route, link, sink::NET_ATTEMPT_FAILED, addr, Some(err));
                    if !plan_is(link, plan_id) {
                        return;
                    }
                }
            }
        }
    }
}

/// A connect attempt failed: true when absorbed into a retry. The attempt's
/// handle is closed here and its `Closed` starts the next address. A failure
/// of an attempt its timer already abandoned is absorbed too.
pub(super) unsafe fn connect_failed(
    c: &mut TransportCore,
    link: OwnerLink,
    err: NodeError,
) -> bool {
    disarm_attempt_timer(c, link);
    let route = c.route;
    let Some(plan) = c.plan.as_deref_mut() else {
        return false;
    };
    if plan.retrying {
        return true;
    }
    plan.last_error = Some(err);
    if let (Some(addr), true) = (plan.attempt, plan.attempt_timeout.is_some()) {
        let (plan_id, last) = (plan.incarnation, plan.remaining.is_empty());
        abandon_attempt(c, link);
        emit_attempt(route, link, sink::NET_ATTEMPT_FAILED, addr, Some(err));
        if !plan_is(link, plan_id) {
            return true;
        }
        if last {
            if let Some(c) = core_of(link) {
                c.plan = None;
            }
            return false;
        }
        attempt_next_address(link);
        return true;
    }
    if plan.remaining.is_empty() {
        c.plan = None;
        return false;
    }
    plan.retrying = true;
    close_attempt(c, link);
    true
}

/// Close the pending attempt's handle; its `Closed` starts the next address.
unsafe fn close_attempt(c: &mut TransportCore, link: OwnerLink) {
    let name = attempt_name(c, link);
    if let Some(entry) = c.entry.as_mut()
        && !entry.closing
    {
        entry.closing = true;
        census::note_submit(OP_CLOSE);
        let handle = entry.handle;
        let _ = with_driver(|driver| driver.close(handle, name.token(OP_CLOSE)));
    }
}
