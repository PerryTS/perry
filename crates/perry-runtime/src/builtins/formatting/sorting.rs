//! The `sorted` option of `util.inspect`: Node sorts the text of an object's
//! entries, keys as they are printed.

use super::settings::{InspectSettingsGuard, Sorted, inspect_settings, user_options};
use crate::gc::RuntimeHandleScope;

pub(super) fn sort_entries(entries: &mut Vec<String>) {
    if entries.len() < 2 {
        return;
    }
    match inspect_settings().sorted {
        Sorted::No => {}
        Sorted::ByText => crate::cold_sort::sort_by(entries, |left, right| {
            left.encode_utf16().cmp(right.encode_utf16())
        }),
        Sorted::ByFunction => sort_by_function(entries),
    }
}

/// `entries.sort( options.sorted )`. The function is the program's: it can
/// throw, collect, and answer without any order.
#[inline(never)]
fn sort_by_function(entries: &mut Vec<String>) {
    let of = |options: f64| {
        // SAFETY: the reader checks the kind of `options`.
        unsafe { crate::builtins::console::decode_dir_option(options, "sorted") }
    };
    let Some(compare) =
        of(user_options()).or_else(|| of(crate::object::util_inspect_default_options_value()))
    else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let compare = scope.root_nanbox_f64(compare);
    let array = {
        let _no_move = crate::gc::GcSuppressScope::new();
        let array = crate::array::js_array_alloc(entries.len() as u32);
        let array = entries.iter().fold(array, |array, entry| {
            let text = crate::value::boxed_text::create_string_f64(entry);
            crate::array::js_array_push_f64(array, text)
        });
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(array as i64))
    };
    let array = || super::value_repr::rooted_array(&array);
    let _own_settings = InspectSettingsGuard::for_program_code();
    let compare = crate::array::js_validate_array_comparator(compare.get_nanbox_f64());
    crate::array::js_array_sort_with_comparator(array().cast_mut(), compare as *const _);
    for (index, entry) in entries.iter_mut().enumerate() {
        let text = crate::array::js_array_get_f64(array(), index as u32);
        *entry = super::jsvalue_string_content(text).unwrap_or_default();
    }
}
