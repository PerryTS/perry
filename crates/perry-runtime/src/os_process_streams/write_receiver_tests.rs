use super::{js_process_stderr, js_process_stdout, write_receiver_fd};

#[test]
fn the_shared_write_picks_its_fd_from_the_receiver() {
    assert_eq!(write_receiver_fd(js_process_stderr()), 2);
    assert_eq!(write_receiver_fd(js_process_stdout()), 1);
    assert_eq!(
        write_receiver_fd(f64::from_bits(crate::value::TAG_UNDEFINED)),
        1
    );
}
