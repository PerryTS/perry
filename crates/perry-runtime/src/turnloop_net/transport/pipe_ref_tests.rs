//! #15580: a Windows pipe's EOF timer is not an owed request. libuv
//! `uv_unref`s its `eof_timer`, so the stream holds the loop through its
//! reading state alone, subject to `ref()`.

use super::*;

#[test]
fn a_pipe_eof_timer_alone_does_not_hold_the_loop() {
    assert!(crate::event_pump::install_net_loop_for_test());
    let timer = with_driver(|driver| {
        let at = driver.now() + std::time::Duration::from_secs(60);
        driver.timer(at, None, token(OP_PIPE_EOF, 1))
    })
    .expect("a test loop is installed")
    .expect("the loop creates a timer");
    let mut entry = Entry::new(timer, 0, false);
    entry.pipe_eof_timer = Some(timer);
    let idle = Backlog::default();
    assert!(!owes_request(&entry, &idle));
    assert!(
        !holds_loop(&entry, &idle, true),
        "not reading: nothing holds the loop"
    );
    assert!(!holds_loop(&entry, &idle, false));
    entry.closing = true;
    assert!(
        holds_loop(&entry, &idle, false),
        "a close is owed whatever the ref"
    );
    let _ = with_driver(|driver| driver.close(timer, token(OP_PIPE_EOF, 1)));
    crate::event_pump::reset_net_loop_for_test();
}
