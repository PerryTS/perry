//! Moving-GC regression for the string-spread character array builder (#9983).

use super::super::*;
use super::support::*;

thread_local! {
    static COPIED_OBJECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn force_minor_before_character_allocation() {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    COPIED_OBJECTS.with(|count| {
        count.set(count.get() + trace.copying_nursery.copied_objects);
    });
}
