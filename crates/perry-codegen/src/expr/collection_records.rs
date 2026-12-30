//! Records of the typed and generic paths that Map and Set operations take.

use super::*;
use crate::expr::record_value::FactsRecord;

fn collection_fact(
    receiver_kind: &str,
    fact_suffix: &str,
    state: &str,
) -> crate::native_value::NativeFactUse {
    crate::native_value::NativeFactUse {
        fact_id: format!("{receiver_kind}.{fact_suffix}"),
        kind: "type_fact".to_string(),
        local_id: None,
        state: state.to_string(),
        detail: fact_suffix.to_string(),
        reason: None,
    }
}

pub(crate) fn record_collection_string_key_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_handle: &str,
    receiver_kind: &'static str,
    helper: &'static str,
) {
    let lowered = LoweredValue::string_ref(key_handle);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![collection_fact(
                receiver_kind,
                "string_key_helper",
                "consumed",
            )],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("selected_helper={helper}"),
                "key_rep=string_ref".to_string(),
                "boxed_key_avoided=true".to_string(),
            ],
        },
    );
}

pub(crate) fn record_collection_string_key_value_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    lowered_value: &LoweredValue,
    receiver_kind: &'static str,
    value_fact_suffix: &'static str,
    helper: &'static str,
) {
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        lowered_value,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![
                collection_fact(receiver_kind, "string_key_helper", "consumed"),
                collection_fact(receiver_kind, value_fact_suffix, "consumed"),
            ],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("selected_helper={helper}"),
                "key_rep=string_ref".to_string(),
                format!("value_rep={}", lowered_value.rep.name()),
                "boxed_key_avoided=true".to_string(),
                "boxed_value_avoided_until_map_slot=true".to_string(),
            ],
        },
    );
}

pub(crate) fn record_collection_string_key_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_box: &str,
    receiver_kind: &'static str,
    helper: &'static str,
    reason: &'static str,
) {
    let lowered = LoweredValue::js_value(key_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: Vec::new(),
            extra_rejected_facts: vec![collection_fact(
                receiver_kind,
                "string_key_helper",
                "rejected",
            )],
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("generic_helper={helper}"),
                format!("typed_collection_rejected={reason}"),
                "key_rep=js_value".to_string(),
            ],
        },
    );
}

/// The collection fact of a selected number key.
#[derive(Clone, Copy)]
pub(crate) struct NumberKeySelected {
    pub(crate) receiver_kind: &'static str,
    pub(crate) fact_suffix: &'static str,
    pub(crate) helper: &'static str,
    pub(crate) key_label: &'static str,
}

pub(crate) fn record_collection_number_key_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_raw: &str,
    NumberKeySelected {
        receiver_kind,
        fact_suffix,
        helper,
        key_label,
    }: NumberKeySelected,
) {
    let lowered = LoweredValue::f64(key_raw.to_string());
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![collection_fact(receiver_kind, fact_suffix, "consumed")],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("selected_helper={helper}"),
                format!("{key_label}_rep=raw_f64"),
                format!("{key_label}_guard=js_typed_f64_arg_guard"),
                "generic_helper_avoided=true".to_string(),
            ],
        },
    );
}

/// The collection fact of a number key that fell back.
#[derive(Clone, Copy)]
pub(crate) struct NumberKeyFallback {
    pub(crate) receiver_kind: &'static str,
    pub(crate) fact_suffix: &'static str,
    pub(crate) helper: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) key_label: &'static str,
}

pub(crate) fn record_collection_number_key_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_box: &str,
    NumberKeyFallback {
        receiver_kind,
        fact_suffix,
        helper,
        reason,
        key_label,
    }: NumberKeyFallback,
) {
    let lowered = LoweredValue::js_value(key_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: Vec::new(),
            extra_rejected_facts: vec![collection_fact(receiver_kind, fact_suffix, "rejected")],
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("generic_helper={helper}"),
                format!("typed_collection_rejected={reason}"),
                format!("{key_label}_rep=js_value"),
            ],
        },
    );
}

/// The collection fact of a selected typed value.
#[derive(Clone, Copy)]
pub(crate) struct TypedValueSelected {
    pub(crate) receiver_kind: &'static str,
    pub(crate) fact_suffix: &'static str,
    pub(crate) helper: &'static str,
    pub(crate) slot_boundary: &'static str,
}

pub(crate) fn record_collection_typed_value_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    lowered_value: &LoweredValue,
    TypedValueSelected {
        receiver_kind,
        fact_suffix,
        helper,
        slot_boundary,
    }: TypedValueSelected,
) {
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        lowered_value,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![collection_fact(receiver_kind, fact_suffix, "consumed")],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("selected_helper={helper}"),
                format!("value_rep={}", lowered_value.rep.name()),
                format!("boxed_value_avoided_until_{slot_boundary}=true"),
            ],
        },
    );
}

/// The collection fact of a typed value that fell back.
#[derive(Clone, Copy)]
pub(crate) struct TypedValueFallback {
    pub(crate) receiver_kind: &'static str,
    pub(crate) fact_suffix: &'static str,
    pub(crate) helper: &'static str,
    pub(crate) reason: &'static str,
}

pub(crate) fn record_collection_typed_value_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    value_box: &str,
    TypedValueFallback {
        receiver_kind,
        fact_suffix,
        helper,
        reason,
    }: TypedValueFallback,
) {
    let lowered = LoweredValue::js_value(value_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: Vec::new(),
            extra_rejected_facts: vec![collection_fact(receiver_kind, fact_suffix, "rejected")],
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("generic_helper={helper}"),
                format!("typed_collection_rejected={reason}"),
                "value_rep=js_value".to_string(),
            ],
        },
    );
}
