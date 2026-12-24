use super::*;

#[test]
fn ticket_keys_and_certificate_byte_conversion() {
    perry_runtime::gc::gc_init();
    let tls = ServerTls::new(ServerOptions {
        ticket_keys: Some([7; 48]),
        ..ServerOptions::default()
    });
    let keys = tls.unwrap().ticket_keys_value();
    assert_eq!(
        unsafe { crate::buffer_b1_test_support::read(keys) },
        vec![7; 48]
    );
    for length in [17, 4096] {
        let der: Vec<u8> = (0..length).map(|i| (i % 251) as u8).collect();
        let value = unsafe { buffer_from_bytes(&der) };
        assert_eq!(unsafe { crate::buffer_b1_test_support::read(value) }, der);
    }
}
