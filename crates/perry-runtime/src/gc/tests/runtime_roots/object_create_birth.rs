//! Final-shape births retain and refresh their prototype across allocation.
use super::*;

struct RelocationGuard(Option<crate::gc::roots::ConservativeStackScanMode>);
impl RelocationGuard {
    fn new() -> Self {
        Self(crate::gc::roots::set_conservative_stack_scan_override(
            Some(crate::gc::roots::ConservativeStackScanMode::Disabled),
        ))
    }
}
impl Drop for RelocationGuard {
    fn drop(&mut self) {
        crate::gc::roots::set_conservative_stack_scan_override(self.0);
    }
}
