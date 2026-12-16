//! The state of the network.

#[macro_export]
macro_rules! export_network {
    ($($network:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_get_status(callback: f64) {
            $($network)::+::get_status(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_on_change(callback: f64) -> f64 {
            $($network)::+::on_change(callback)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_stop_on_change(id: f64) {
            $($network)::+::stop_on_change(id);
        }
    };
}
