use super::*;

type Part = (&'static str, String);
type RangePart = (&'static str, String, &'static str);

/// ICU joins the two endpoints with thin spaces around the en dash.
#[cfg(not(feature = "intl-datetime"))]
const RANGE_SEPARATOR: &str = "\u{2009}\u{2013}\u{2009}";

/// Shared steps of `formatRange` / `formatRangeToParts`: require matching
/// endpoint brands and calendars, then convert each endpoint to clipped epoch
/// milliseconds. A descending range is valid and is deliberately not rejected.
pub(crate) fn date_time_range_clip(method: &str, start: f64, end: f64) -> (f64, f64) {
    let sj = JSValue::from_bits(start.to_bits());
    let ej = JSValue::from_bits(end.to_bits());
    if sj.is_undefined() || ej.is_undefined() {
        throw_type_error(&format!(
            "Intl.DateTimeFormat.prototype.{method} called with undefined startDate or endDate"
        ));
    }
    if range_type_tag(start) != range_type_tag(end) {
        throw_type_error(&format!(
            "Intl.DateTimeFormat.prototype.{method} called with values of different types"
        ));
    }
    if let (Some(cs), Some(ce)) = (
        crate::temporal::temporal_calendar_id(start),
        crate::temporal::temporal_calendar_id(end),
    ) {
        if cs != ce {
            throw_range_error(&format!(
                "Intl.DateTimeFormat.prototype.{method}: both values must use the same calendar"
            ));
        }
    }
    (date_arg_to_clipped_ms(start), date_arg_to_clipped_ms(end))
}

fn range_type_tag(value: f64) -> u8 {
    crate::temporal::temporal_kind(value).map_or(0xFF, |kind| kind as u8)
}

fn tagged(parts: impl IntoIterator<Item = Part>, source: &'static str) -> Vec<RangePart> {
    parts
        .into_iter()
        .map(|(ty, value)| (ty, value, source))
        .collect()
}

#[cfg(feature = "intl-datetime")]
fn append_tagged(out: &mut Vec<RangePart>, parts: &[Part], source: &'static str) {
    out.extend(parts.iter().map(|(ty, value)| (*ty, value.clone(), source)));
}

#[cfg(feature = "intl-datetime")]
mod interval;

/// The range parts of two endpoints that format differently: the CLDR
/// interval of the locale, else both endpoints joined by ICU's separator.
fn range_parts(
    obj: *const ObjectHeader,
    xy: (f64, f64),
    temporal_kind: Option<crate::temporal::TemporalKind>,
    px: Vec<Part>,
    py: Vec<Part>,
) -> Vec<RangePart> {
    #[cfg(feature = "intl-datetime")]
    return interval::range_parts(obj, xy, temporal_kind, &px, &py);
    #[cfg(not(feature = "intl-datetime"))]
    {
        let _ = (obj, xy, temporal_kind);
        let mut out = tagged(px, "startRange");
        out.push(("literal", RANGE_SEPARATOR.to_string(), "shared"));
        out.extend(tagged(py, "endRange"));
        out
    }
}

fn range_endpoint_parts(
    obj: *const ObjectHeader,
    x: f64,
    y: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> (Vec<Part>, Vec<Part>) {
    (
        format_parts_with_dtf_obj(obj, x, temporal_kind),
        format_parts_with_dtf_obj(obj, y, temporal_kind),
    )
}

pub(crate) fn date_time_format_range_value(
    obj: *const ObjectHeader,
    method: &str,
    start: f64,
    end: f64,
) -> f64 {
    let temporal_kind = crate::temporal::temporal_kind(start);
    let (x, y) = date_time_range_clip(method, start, end);
    let (px, py) = range_endpoint_parts(obj, x, y, temporal_kind);
    let text = if px == py {
        px.into_iter().map(|part| part.1).collect::<String>()
    } else {
        range_parts(obj, (x, y), temporal_kind, px, py)
            .into_iter()
            .map(|part| part.1)
            .collect()
    };
    string_value(&text)
}

/// Convert range parts to JS objects carrying the ECMA-402 `source` field.
pub(crate) fn range_parts_to_js_array(parts: &[RangePart]) -> f64 {
    let mut arr = js_array_alloc(parts.len() as u32);
    for (ty, val, source) in parts {
        let obj = js_object_alloc(0, 3);
        set_field(obj, "type", string_value(ty));
        set_field(obj, "value", string_value(val));
        set_field(obj, "source", string_value(source));
        arr = js_array_push_f64(arr, js_nanbox_pointer(obj as i64));
    }
    js_nanbox_pointer(arr as i64)
}

pub(crate) fn date_time_format_range_parts_value(
    obj: *const ObjectHeader,
    method: &str,
    start: f64,
    end: f64,
) -> f64 {
    let temporal_kind = crate::temporal::temporal_kind(start);
    let (x, y) = date_time_range_clip(method, start, end);
    let (px, py) = range_endpoint_parts(obj, x, y, temporal_kind);
    let parts = if px == py {
        tagged(px, "shared")
    } else {
        range_parts(obj, (x, y), temporal_kind, px, py)
    };
    range_parts_to_js_array(&parts)
}

pub(crate) extern "C" fn date_time_format_range_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    start: f64,
    end: f64,
) -> f64 {
    let obj = this_intl_object(this, "formatRange", KIND_DATE_TIME);
    if let Some(kind) = crate::temporal::temporal_kind(start) {
        validate_temporal_dtf_overlap(kind, obj);
    }
    date_time_format_range_value(obj, "formatRange", start, end)
}

pub(crate) extern "C" fn date_time_format_range_to_parts_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    start: f64,
    end: f64,
) -> f64 {
    let obj = this_intl_object(this, "formatRangeToParts", KIND_DATE_TIME);
    if let Some(kind) = crate::temporal::temporal_kind(start) {
        validate_temporal_dtf_overlap(kind, obj);
    }
    date_time_format_range_parts_value(obj, "formatRangeToParts", start, end)
}
