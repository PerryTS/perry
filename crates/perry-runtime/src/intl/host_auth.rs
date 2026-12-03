//! The exact identities of the Intl functions, for a native host.
//!
//! A host admits a call into a runtime builtin only when the closure's
//! `JsFunctionInfo` is a known concrete implementation (as every other
//! family's `is_method_info`). Each Intl function's identity is the static
//! info its own declaration site defines; this list names those statics,
//! by their image link name (`fn_info!(import ..)`, resolved by the linker)
//! or, for the four sites whose spelling an exported prototype method already
//! takes, through their module's accessor. Constant data: no runtime table,
//! no lock, nothing recorded at allocation; a name that no longer matches a
//! declaration is a link error, not a silent miss.
use crate::closure::JsFunctionInfo;

/// Every Intl function body's info: namespace functions, constructors and
/// their `supportedLocalesOf`, prototype methods and getters, and the
/// per-instance (bound) methods.
#[rustfmt::skip]
pub(crate) fn infos() -> [*const JsFunctionInfo; 93] {
    let [format, to_parts, resolved] = super::duration_format::instance_methods();
    [
        crate::fn_info!(import crate::intl::number_format::number_format_bound_format_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::date_collator::date_time_format_bound_format_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::date_collator::collator_bound_compare_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::segmenter::segmenter_bound_segment_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::segmenter::segmenter_bound_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_bound_format_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_bound_to_parts_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_bound_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_bound_format_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_bound_to_parts_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_bound_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locales::get_canonical_locales_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::locales::supported_values_of_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::constructor_thunks::number_format_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::number_format::number_format_to_parts_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::number_format::number_format_range_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::number_format::number_format_range_to_parts_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::number_format::number_format_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::number_format::number_format_format_getter_thunk, 0; with_name("get format"), with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::date_time_format_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::date_collator::date_time_format_to_parts_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::date_collator::range::date_time_format_range_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::date_collator::range::date_time_format_range_to_parts_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::date_collator::date_time_format_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::date_collator::date_time_format_format_getter_thunk, 0; with_name("get format"), with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::collator_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::date_collator::collator_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::date_collator::collator_compare_getter_thunk, 0; with_name("get compare"), with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::segmenter_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::segmenter::segmenter_segment_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::segmenter::segmenter_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::list_format_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_format_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_to_parts_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::list_format_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::relative_time_format_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_format_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_to_parts_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::list_relative_plural::rtf_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::constructor_thunks::plural_rules_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::plural_rules_select_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::plural_rules_select_range_thunk, 2; with_declared(2)),
        crate::fn_info!(import crate::intl::list_relative_plural::plural_rules_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::duration_format::constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::duration_format::format_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::duration_format::to_parts_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::duration_format::resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::display_names::constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::display_names::of_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::display_names::resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::display_names::bound_of_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::display_names::bound_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::supported_locales_of_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::list_relative_plural::plural_rules_bound_select_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::list_relative_plural::plural_rules_bound_resolved_options_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_to_string, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_maximize, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_minimize, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_calendars, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_collations, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_hour_cycles, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_numbering_systems, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_time_zones, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_text_info, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_bound_get_week_info, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_constructor_thunk, 1; with_rest(0)),
        crate::fn_info!(import crate::intl::locale::locale_to_string_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_maximize_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_minimize_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_calendars_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_collations_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_hour_cycles_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_numbering_systems_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_time_zones_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_text_info_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::locale_get_week_info_thunk, 0; with_declared(0)),
        crate::fn_info!(import crate::intl::locale::getter_base_name, 0; with_name("get baseName"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_language, 0; with_name("get language"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_script, 0; with_name("get script"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_region, 0; with_name("get region"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_calendar, 0; with_name("get calendar"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_case_first, 0; with_name("get caseFirst"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_collation, 0; with_name("get collation"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_hour_cycle, 0; with_name("get hourCycle"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_numeric, 0; with_name("get numeric"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_first_day_of_week, 0; with_name("get firstDayOfWeek"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::locale::getter_numbering_system, 0; with_name("get numberingSystem"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        crate::fn_info!(import crate::intl::segmenter::segmenter_containing_thunk, 1; with_declared(1)),
        crate::fn_info!(import crate::intl::segmenter::segments_iterator_thunk, 0; with_declared(0)),
        format.1,
        to_parts.1,
        resolved.1,
        super::list_relative_plural::instance_select_range_info(),
    ]
}

/// Whether `info` is one of the Intl implementation's own infos.
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    infos().iter().any(|entry| std::ptr::eq(*entry, info))
}
