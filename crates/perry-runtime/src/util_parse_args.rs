//! Focused `util.parseArgs(config)` support for Node-compatible CLI option
//! parsing.
//!
//! GC discipline: every heap value this file holds across a call that can
//! allocate (a key birth, a string birth, an object or array add, a getter)
//! lives in a handle of the caller's [`RuntimeHandleScope`] and is read from
//! that handle after the call; no raw copy of a heap value outlives the next
//! allocation. Property keys are born first, then the object and the value are
//! read from their handles.

use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::layout_desc::StaticAtom;
use crate::object::runtime_layouts::{
    PARSE_ARGS_ATOM_ALLOW_NEGATIVE, PARSE_ARGS_ATOM_ALLOW_POSITIONALS, PARSE_ARGS_ATOM_ARGS,
    PARSE_ARGS_ATOM_DEFAULT, PARSE_ARGS_ATOM_MULTIPLE, PARSE_ARGS_ATOM_OPTIONS,
    PARSE_ARGS_ATOM_SHORT, PARSE_ARGS_ATOM_STRICT, PARSE_ARGS_ATOM_TOKENS, PARSE_ARGS_ATOM_TYPE,
    parse_args_slot as slot,
};
use crate::object::{
    ObjectHeader, js_object_alloc, js_object_get_field_by_name_f64, js_object_keys,
    js_object_set_field_by_name,
};
use crate::string::{StringHeader, js_string_from_bytes, js_string_materialize_to_heap};
use crate::value::{JSValue, TAG_FALSE, TAG_HOLE, TAG_TRUE, TAG_UNDEFINED};

const TAG_UNDEFINED_F64: f64 = f64::from_bits(TAG_UNDEFINED);

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionKind {
    Boolean,
    String,
}

struct OptionSpec<'s> {
    kind: OptionKind,
    multiple: bool,
    default_value: Option<RuntimeHandle<'s>>,
    /// Sabotage twin of the default's root (tests only): the raw value read
    /// before later descriptors ran, applied as if it were still current.
    #[cfg(test)]
    stale_default: Option<f64>,
}

/// The option specs in the order of `options`' own keys (Node's
/// `ObjectEntries(options)` order), and the short letters in the same order.
/// Option counts are small; a lookup is a scan, and the first option that
/// declares a letter owns it, as Node's `findLongOptionForShort`.
#[derive(Default)]
struct ParseSpecs<'s> {
    options: Vec<(String, OptionSpec<'s>)>,
    // Names the `default_value` handles of `options`.
    keep: crate::gc::RootedSlice<'s>,
    shorts: Vec<(char, usize)>,
}

impl<'s> ParseSpecs<'s> {
    fn option(&self, name: &str) -> Option<&OptionSpec<'s>> {
        self.options
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, spec)| spec)
    }

    /// The long option `-<short>` names: the first option declaring `short`,
    /// else a single-letter long option of that name (Node:
    /// `findLongOptionForShort` returns the letter itself).
    fn long_for_short(&self, short: char) -> Option<(&str, &OptionSpec<'s>)> {
        if let Some(&(_, index)) = self.shorts.iter().find(|(c, _)| *c == short) {
            let (name, spec) = &self.options[index];
            return Some((name, spec));
        }
        let mut buf = [0u8; 4];
        let letter: &str = short.encode_utf8(&mut buf);
        self.options
            .iter()
            .find(|(n, _)| n == letter)
            .map(|(name, spec)| (name.as_str(), spec))
    }
}

/// One argument: its text when it is a string (re-born per use), and the
/// value itself, rooted, for a non-string element of `args`.
struct ArgValue<'s> {
    value: RuntimeHandle<'s>,
    text: Option<String>,
}

impl ArgValue<'_> {
    fn result_value(&self) -> f64 {
        match &self.text {
            Some(text) => string_value(text),
            None => self.value.get_nanbox_f64(),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_parse_args(config_value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let config = scope.root_nanbox_f64(config_value);

    let strict = get_bool_prop(&config, &PARSE_ARGS_ATOM_STRICT).unwrap_or(true);
    let allow_positionals =
        get_bool_prop(&config, &PARSE_ARGS_ATOM_ALLOW_POSITIONALS).unwrap_or(!strict);
    let allow_negative = get_bool_prop(&config, &PARSE_ARGS_ATOM_ALLOW_NEGATIVE).unwrap_or(false);
    let return_tokens = get_bool_prop(&config, &PARSE_ARGS_ATOM_TOKENS).unwrap_or(false);

    let args_value = scope.root_nanbox_f64(get_prop(&config, Name::Atom(&PARSE_ARGS_ATOM_ARGS)));
    let args = args_from_value(&scope, &args_value);
    let options = scope.root_nanbox_f64(get_prop(&config, Name::Atom(&PARSE_ARGS_ATOM_OPTIONS)));
    let specs = specs_from_value(&scope, &options);

    let values = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto_ordinary(0));
    let positionals = scope.root_raw_mut_ptr(js_array_alloc(0));
    let tokens = return_tokens.then(|| scope.root_raw_mut_ptr(js_array_alloc(0)));
    let tokens = tokens.as_ref();
    // The positional a token reports, re-rooted per argument.
    let item = scope.root_nanbox_f64(TAG_UNDEFINED_F64);

    let positional = |i: usize, arg: &ArgValue<'_>| {
        push_array_value(&positionals, arg.result_value());
        if let Some(tokens) = tokens {
            item.set_nanbox_f64(arg.result_value());
            push_token(
                tokens,
                TokenParts {
                    kind: "positional",
                    name: None,
                    raw_name: None,
                    value: Some(&item),
                    index: i,
                    inline_value: None,
                },
            );
        }
    };

    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];

        let Some(arg_text) = arg.text.as_deref() else {
            if !allow_positionals {
                throw_parse_args_error(
                    "ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL",
                    "Unexpected positional argument",
                );
            }
            positional(i, arg);
            i += 1;
            continue;
        };

        if arg_text == "--" {
            if let Some(tokens) = tokens {
                push_token(
                    tokens,
                    TokenParts {
                        kind: "option-terminator",
                        name: None,
                        raw_name: None,
                        value: None,
                        index: i,
                        inline_value: None,
                    },
                );
            }
            i += 1;
            while i < args.len() {
                positional(i, &args[i]);
                i += 1;
            }
            break;
        }

        if let Some(long) = arg_text.strip_prefix("--") {
            parse_long_option(
                &args,
                &mut i,
                long,
                &specs,
                allow_negative,
                strict,
                &values,
                tokens,
            );
            i += 1;
            continue;
        }

        if arg_text.starts_with('-') && arg_text.len() > 1 {
            parse_short_option(&args, &mut i, arg_text, &specs, strict, &values, tokens);
            i += 1;
            continue;
        }

        if !allow_positionals {
            throw_parse_args_error(
                "ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL",
                "Unexpected positional argument",
            );
        }
        positional(i, arg);
        i += 1;
    }

    apply_defaults(&values, &specs);

    // Node's `{ values, positionals }`, with `tokens` last when asked for, born
    // on its declared layout: the hole in the optional `tokens` slot leaves
    // that key absent. The builder's cells are rooted across the birth.
    crate::object::runtime_layouts::runtime_record!(result, PARSE_ARGS_RESULT);
    result.set(
        slot::VALUES,
        JSValue::pointer(values.get_raw_const_ptr::<u8>()),
    );
    result.set(
        slot::POSITIONALS,
        JSValue::pointer(positionals.get_raw_const_ptr::<u8>()),
    );
    result.set(
        slot::TOKENS,
        match tokens {
            Some(tokens) => JSValue::pointer(tokens.get_raw_const_ptr::<u8>()),
            None => JSValue::from_bits(TAG_HOLE),
        },
    );
    boxed_ptr(result.finish() as *const u8)
}

#[allow(clippy::too_many_arguments)]
fn parse_long_option(
    args: &[ArgValue<'_>],
    index: &mut usize,
    long: &str,
    specs: &ParseSpecs<'_>,
    allow_negative: bool,
    strict: bool,
    values: &RuntimeHandle<'_>,
    tokens: Option<&RuntimeHandle<'_>>,
) {
    let scope = RuntimeHandleScope::new();
    if let Some(negative_name) = long.strip_prefix("no-") {
        if allow_negative {
            if let Some(spec) = specs.option(negative_name) {
                if spec.kind == OptionKind::Boolean {
                    let raw_negative = format!("--no-{negative_name}");
                    let value = scope.root_nanbox_f64(bool_value(false));
                    set_option_value(values, negative_name, &value, spec);
                    if let Some(tokens) = tokens {
                        push_token(
                            tokens,
                            TokenParts {
                                kind: "option",
                                name: Some(negative_name),
                                raw_name: Some(&raw_negative),
                                value: None,
                                index: *index,
                                inline_value: None,
                            },
                        );
                    }
                    return;
                }
            }
        }
        if strict {
            throw_unknown_option(&format!("--{long}"));
        }
    }

    let (name, inline_value) = match long.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (long, None),
    };
    let raw_name = format!("--{name}");
    let Some(spec) = specs.option(name) else {
        if strict {
            throw_unknown_option(&raw_name);
        }
        let value = scope.root_nanbox_f64(match inline_value {
            Some(value) => string_value(value),
            None => bool_value(true),
        });
        set_prop(values, Name::User(name), &value);
        if let Some(tokens) = tokens {
            push_token(
                tokens,
                TokenParts {
                    kind: "option",
                    name: Some(name),
                    raw_name: Some(&raw_name),
                    value: inline_value.map(|_| &value),
                    index: *index,
                    inline_value: inline_value.map(|_| true),
                },
            );
        }
        return;
    };

    match spec.kind {
        OptionKind::Boolean => {
            if inline_value.is_some() {
                throw_invalid_option_value(&raw_name);
            }
            let value = scope.root_nanbox_f64(bool_value(true));
            set_option_value(values, name, &value, spec);
            if let Some(tokens) = tokens {
                push_token(
                    tokens,
                    TokenParts {
                        kind: "option",
                        name: Some(name),
                        raw_name: Some(&raw_name),
                        value: None,
                        index: *index,
                        inline_value: None,
                    },
                );
            }
        }
        OptionKind::String => {
            let (value, inline) = match inline_value {
                Some(value) => (string_value(value), true),
                None => {
                    if *index + 1 >= args.len() {
                        throw_invalid_option_value(&raw_name);
                    }
                    *index += 1;
                    if args[*index].text.is_none() {
                        throw_invalid_option_value(&raw_name);
                    }
                    (args[*index].result_value(), false)
                }
            };
            let value = scope.root_nanbox_f64(value);
            set_option_value(values, name, &value, spec);
            if let Some(tokens) = tokens {
                push_token(
                    tokens,
                    TokenParts {
                        kind: "option",
                        name: Some(name),
                        raw_name: Some(&raw_name),
                        value: Some(&value),
                        index: *index - usize::from(!inline),
                        inline_value: Some(inline),
                    },
                );
            }
        }
    }
}

fn parse_short_option(
    args: &[ArgValue<'_>],
    index: &mut usize,
    arg: &str,
    specs: &ParseSpecs<'_>,
    strict: bool,
    values: &RuntimeHandle<'_>,
    tokens: Option<&RuntimeHandle<'_>>,
) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(bool_value(true));
    let chars: Vec<(usize, char)> = arg[1..].char_indices().collect();
    let mut pos = 0usize;
    while pos < chars.len() {
        let (byte_offset, short) = chars[pos];
        let raw_short = format!("-{short}");
        let Some((long_name, spec)) = specs.long_for_short(short) else {
            if strict {
                throw_unknown_option(&raw_short);
            }
            let unknown_name = short.to_string();
            value.set_nanbox_f64(bool_value(true));
            set_prop(values, Name::User(&unknown_name), &value);
            if let Some(tokens) = tokens {
                push_token(
                    tokens,
                    TokenParts {
                        kind: "option",
                        name: Some(&unknown_name),
                        raw_name: Some(&raw_short),
                        value: None,
                        index: *index,
                        inline_value: None,
                    },
                );
            }
            pos += 1;
            continue;
        };
        match spec.kind {
            OptionKind::Boolean => {
                value.set_nanbox_f64(bool_value(true));
                set_option_value(values, long_name, &value, spec);
                if let Some(tokens) = tokens {
                    push_token(
                        tokens,
                        TokenParts {
                            kind: "option",
                            name: Some(long_name),
                            raw_name: Some(&raw_short),
                            value: None,
                            index: *index,
                            inline_value: None,
                        },
                    );
                }
                pos += 1;
            }
            OptionKind::String => {
                let rest_start = 1 + byte_offset + short.len_utf8();
                let rest = &arg[rest_start..];
                let inline = if rest.is_empty() {
                    if *index + 1 >= args.len() {
                        throw_invalid_option_value(&raw_short);
                    }
                    *index += 1;
                    if args[*index].text.is_none() {
                        throw_invalid_option_value(&raw_short);
                    }
                    value.set_nanbox_f64(args[*index].result_value());
                    false
                } else {
                    value.set_nanbox_f64(string_value(rest));
                    true
                };
                set_option_value(values, long_name, &value, spec);
                if let Some(tokens) = tokens {
                    push_token(
                        tokens,
                        TokenParts {
                            kind: "option",
                            name: Some(long_name),
                            raw_name: Some(&raw_short),
                            value: Some(&value),
                            index: *index - usize::from(!inline),
                            inline_value: Some(inline),
                        },
                    );
                }
                break;
            }
        }
    }
}

/// Read `options` into specs, in Node's order: first every own enumerable
/// entry of `options` (`ObjectEntries`: all of its getters run here), then
/// each descriptor. When `options`' shape proves plain data (the
/// CopyDataProperties proof of object spread) the entries are read by one
/// walk of its key list; any other `options` takes `Object.keys` + a by-name
/// get per key.
fn specs_from_value<'s>(
    scope: &'s RuntimeHandleScope,
    options: &RuntimeHandle<'s>,
) -> ParseSpecs<'s> {
    let mut specs = ParseSpecs::default();
    let options_value = options.get_nanbox_f64();
    if is_nullish(options_value) {
        return specs;
    };
    if object_ptr(options_value).is_none() {
        throw_invalid_arg_type(
            "The \"options\" argument must be of type object",
            options_value,
        );
    }

    let mut entries_keep = crate::gc::RootedSlice::new();
    let mut entries: Vec<(String, RuntimeHandle<'s>)> = Vec::new();
    if let Some(count) = unsafe { crate::object::plain_data_len(options_value) } {
        // No user code runs in this walk; each entry is read again from the
        // handle, and each descriptor is rooted before the next push.
        entries.reserve(count as usize);
        for pos in 0..count {
            let (key, desc) =
                unsafe { crate::object::plain_data_entry(options.get_nanbox_f64(), pos) }
                    .expect("a plain options record keeps its keys during the walk");
            let Some(name) = string_from_value(f64::from_bits(key)) else {
                continue;
            };
            entries.push((
                name,
                scope
                    .root_nanbox_f64(f64::from_bits(desc))
                    .held(&mut entries_keep),
            ));
        }
    } else {
        let options_obj = object_ptr(options_value).expect("checked above");
        let keys = scope.root_raw_mut_ptr(js_object_keys(options_obj));
        let count = js_array_length(keys.get_raw_const_ptr());
        entries.reserve(count as usize);
        for i in 0..count {
            let key_value = js_array_get_f64(keys.get_raw_const_ptr(), i);
            let Some(name) = string_from_value(key_value) else {
                continue;
            };
            let Some(key_ptr) = string_ptr_from_value(key_value) else {
                continue;
            };
            let options_obj = object_ptr(options.get_nanbox_f64()).expect("checked above");
            let desc = js_object_get_field_by_name_f64(options_obj, key_ptr);
            entries.push((name, scope.root_nanbox_f64(desc).held(&mut entries_keep)));
        }
    }

    let fields = DescFields::new(scope);
    specs.options.reserve(entries.len());
    for (name, desc) in entries {
        let desc_value = desc.get_nanbox_f64();
        if object_ptr(desc_value).is_none() {
            throw_invalid_arg_type(
                &format!("The \"options.{name}\" property must be of type object"),
                desc_value,
            );
        }
        fields.read(&desc);

        // Node: `objectGetOwn(optionConfig, 'type')`: an own key only.
        let type_value = fields.own(&desc, Field::Type).unwrap_or(TAG_UNDEFINED_F64);
        let kind = if string_value_is(type_value, b"string") {
            OptionKind::String
        } else if string_value_is(type_value, b"boolean") {
            OptionKind::Boolean
        } else {
            throw_invalid_union_type(&format!("options.{name}.type"), type_value)
        };
        if let Some(short_value) = fields.own(&desc, Field::Short) {
            let Some(short_string) = string_from_value(short_value) else {
                throw_invalid_arg_type(
                    &format!("The \"options.{name}.short\" property must be of type string"),
                    short_value,
                );
            };
            let mut letters = short_string.chars();
            let (Some(short), None) = (letters.next(), letters.next()) else {
                throw_invalid_arg_value_single_char(
                    &format!("options.{name}.short"),
                    &short_string,
                );
            };
            specs.shorts.push((short, specs.options.len()));
        }
        // One read of `multiple` (Node: `objectGetOwn` + `ObjectHasOwn`).
        let mut multiple = false;
        if let Some(multiple_value) = fields.own(&desc, Field::Multiple) {
            if !JSValue::from_bits(multiple_value.to_bits()).is_bool() {
                throw_invalid_arg_type(
                    &format!("The \"options.{name}.multiple\" property must be of type boolean"),
                    multiple_value,
                );
            }
            multiple = multiple_value.to_bits() == TAG_TRUE;
        }
        let default_value = fields
            .own(&desc, Field::Default)
            .filter(|value| !JSValue::from_bits(value.to_bits()).is_undefined());
        if let Some(value) = default_value {
            validate_default(&name, kind, multiple, value);
        }
        specs.options.push((
            name,
            OptionSpec {
                kind,
                multiple,
                #[cfg(test)]
                stale_default: default_value.filter(|_| sabotage::stale_default()),
                default_value: default_value
                    .map(|value| scope.root_nanbox_f64(value).held(&mut specs.keep)),
            },
        ));
    }
    specs
}

#[derive(Clone, Copy)]
enum Field {
    Type,
    Short,
    Multiple,
    Default,
}

impl Field {
    const ALL: [Field; 4] = [Field::Type, Field::Short, Field::Multiple, Field::Default];

    fn name(self) -> &'static [u8] {
        match self {
            Field::Type => b"type",
            Field::Short => b"short",
            Field::Multiple => b"multiple",
            Field::Default => b"default",
        }
    }

    fn atom(self) -> &'static StaticAtom {
        match self {
            Field::Type => &PARSE_ARGS_ATOM_TYPE,
            Field::Short => &PARSE_ARGS_ATOM_SHORT,
            Field::Multiple => &PARSE_ARGS_ATOM_MULTIPLE,
            Field::Default => &PARSE_ARGS_ATOM_DEFAULT,
        }
    }
}

/// The four own fields parseArgs reads from one option descriptor. When the
/// descriptor's shape proves plain data, [`DescFields::read`] takes them in
/// one walk of its key list into rooted slots (no user code can run in
/// between, so the walk is the descriptor's state at the first read); an
/// absent field is then a proven-absent own key. Any other descriptor (a
/// getter, holes, non-enumerable keys, a proxy) reads each field by name, in
/// Node's order, at the point of use.
struct DescFields<'s> {
    slots: [RuntimeHandle<'s>; 4],
    /// Bit `f` set: field `f` is an own key (meaningful when `plain`).
    present: std::cell::Cell<u8>,
    plain: std::cell::Cell<bool>,
}

impl<'s> DescFields<'s> {
    fn new(scope: &'s RuntimeHandleScope) -> Self {
        let slot = || scope.root_nanbox_f64(TAG_UNDEFINED_F64);
        DescFields {
            slots: [slot(), slot(), slot(), slot()],
            present: std::cell::Cell::new(0),
            plain: std::cell::Cell::new(false),
        }
    }

    fn read(&self, desc: &RuntimeHandle<'_>) {
        self.present.set(0);
        self.plain.set(false);
        let value = desc.get_nanbox_f64();
        let Some(count) = (unsafe { crate::object::plain_data_len(value) }) else {
            return;
        };
        let mut present = 0u8;
        for pos in 0..count {
            let (key, bits) = unsafe { crate::object::plain_data_entry(value, pos) }
                .expect("a plain descriptor keeps its keys during the walk");
            let key = f64::from_bits(key);
            if let Some(field) = Field::ALL
                .into_iter()
                .find(|field| string_value_is(key, field.name()))
            {
                present |= 1 << field as u8;
                self.slots[field as usize].set_nanbox_u64(bits);
            }
        }
        self.present.set(present);
        self.plain.set(true);
    }

    /// The own value of `field`, or None when `desc` has no such own key.
    fn own(&self, desc: &RuntimeHandle<'_>, field: Field) -> Option<f64> {
        if self.plain.get() {
            return (self.present.get() & (1 << field as u8) != 0)
                .then(|| self.slots[field as usize].get_nanbox_f64());
        }
        if !has_own(
            || object_ptr(desc.get_nanbox_f64()),
            Name::Atom(field.atom()),
        ) {
            return None;
        }
        Some(get_prop(desc, Name::Atom(field.atom())))
    }
}

/// Validate a descriptor's `default` (no allocation on the passing path).
fn validate_default(name: &str, kind: OptionKind, multiple: bool, value: f64) {
    if multiple {
        let Some(arr) = array_ptr(value) else {
            throw_invalid_arg_type(
                &format!("The \"options.{name}.default\" property must be an instance of Array"),
                value,
            );
        };
        let len = js_array_length(arr);
        for i in 0..len {
            validate_default_element(name, kind, js_array_get_f64(arr, i));
        }
        return;
    }
    validate_default_element(name, kind, value);
}

fn validate_default_element(name: &str, kind: OptionKind, value: f64) {
    match kind {
        OptionKind::String => {
            if crate::string::with_string_value_bytes(value, |_| ()).is_none() {
                throw_invalid_arg_type(
                    &format!("The \"options.{name}.default\" property must be of type string"),
                    value,
                );
            }
        }
        OptionKind::Boolean => {
            if !JSValue::from_bits(value.to_bits()).is_bool() {
                throw_invalid_arg_type(
                    &format!("The \"options.{name}.default\" property must be of type boolean"),
                    value,
                );
            }
        }
    }
}

fn args_from_value<'s>(
    scope: &'s RuntimeHandleScope,
    args: &RuntimeHandle<'s>,
) -> Vec<ArgValue<'s>> {
    let args_value = args.get_nanbox_f64();
    let jsvalue = JSValue::from_bits(args_value.to_bits());
    if jsvalue.is_undefined() {
        let argv = crate::os::js_process_argv();
        if argv.is_null() {
            return Vec::new();
        }
        let argv = scope.root_raw_mut_ptr(argv);
        return args_from_array(scope, || argv.get_raw_const_ptr(), 2);
    }
    if jsvalue.is_null() {
        return Vec::new();
    }
    if array_ptr(args_value).is_none() {
        throw_invalid_arg_type(
            "The \"args\" argument must be an instance of Array",
            args_value,
        );
    }
    args_from_array(
        scope,
        || array_ptr(args.get_nanbox_f64()).expect("checked above"),
        0,
    )
}

/// The elements of an array from index `start`, each rooted; `array` reads
/// the array from its handle.
fn args_from_array<'s>(
    scope: &'s RuntimeHandleScope,
    array: impl Fn() -> *const crate::array::ArrayHeader,
    start: u32,
) -> Vec<ArgValue<'s>> {
    let len = js_array_length(array());
    let mut out_keep = crate::gc::RootedSlice::new();
    let mut out = Vec::with_capacity(len.saturating_sub(start) as usize);
    for i in start..len {
        let value = js_array_get_f64(array(), i);
        out.push(ArgValue {
            text: string_from_value(value),
            value: scope.root_nanbox_f64(value).held(&mut out_keep),
        });
    }
    out
}

struct TokenParts<'a> {
    kind: &'a str,
    name: Option<&'a str>,
    raw_name: Option<&'a str>,
    value: Option<&'a RuntimeHandle<'a>>,
    index: usize,
    inline_value: Option<bool>,
}

/// A token in Node's key order: kind, name, rawName, index, value, inlineValue
/// (`--` reports kind and index only).
fn push_token(tokens: &RuntimeHandle<'_>, parts: TokenParts<'_>) {
    let scope = RuntimeHandleScope::new();
    let token = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    let field = scope.root_nanbox_f64(string_value(parts.kind));
    set_prop(&token, Name::Fixed(b"kind"), &field);
    if let Some(name) = parts.name {
        field.set_nanbox_f64(string_value(name));
        set_prop(&token, Name::Fixed(b"name"), &field);
    }
    if let Some(raw_name) = parts.raw_name {
        field.set_nanbox_f64(string_value(raw_name));
        set_prop(&token, Name::Fixed(b"rawName"), &field);
    }
    field.set_nanbox_f64(JSValue::number(parts.index as f64).as_f64_bits());
    set_prop(&token, Name::Fixed(b"index"), &field);
    if let Some(value) = parts.value {
        set_prop(&token, Name::Fixed(b"value"), value);
    }
    if let Some(inline_value) = parts.inline_value {
        field.set_nanbox_f64(bool_value(inline_value));
        set_prop(&token, Name::Fixed(b"inlineValue"), &field);
    }
    push_array_value(tokens, boxed_ptr(token.get_raw_const_ptr::<u8>()));
}

/// Push `value` (already born: it is the argument, evaluated before the
/// array is read from its handle).
fn push_array_value(arr_handle: &RuntimeHandle<'_>, value: f64) {
    let arr = js_array_push_f64(arr_handle.get_raw_mut_ptr(), value);
    arr_handle.set_raw_mut_ptr(arr);
}

fn set_option_value(
    values: &RuntimeHandle<'_>,
    name: &str,
    value: &RuntimeHandle<'_>,
    spec: &OptionSpec<'_>,
) {
    if !spec.multiple {
        set_prop(values, Name::User(name), value);
        return;
    }
    let scope = RuntimeHandleScope::new();
    let key = Name::User(name).key();
    let current = js_object_get_field_by_name_f64(values.get_raw_mut_ptr(), key);
    let arr = match array_ptr(current) {
        Some(arr) => arr as *mut crate::array::ArrayHeader,
        None => js_array_alloc(0),
    };
    let arr = js_array_push_f64(arr, value.get_nanbox_f64());
    let arr = scope.root_nanbox_f64(boxed_ptr(arr as *const u8));
    set_prop(values, Name::User(name), &arr);
}

fn apply_defaults(values: &RuntimeHandle<'_>, specs: &ParseSpecs<'_>) {
    for (name, spec) in &specs.options {
        let Some(default_value) = &spec.default_value else {
            continue;
        };
        if has_own(|| Some(values.get_raw_const_ptr()), Name::User(name)) {
            continue;
        }
        #[cfg(test)]
        if let Some(stale) = spec.stale_default {
            default_value.set_nanbox_f64(stale);
        }
        set_prop(values, Name::User(name), default_value);
    }
}

/// A property name: a config or descriptor name is its image atom (never
/// minted); a token key spelled in this file is its property atom
/// (`static_key_atom`, R-PA-ATOM-KEYS); a user option name is born per use.
#[derive(Clone, Copy)]
enum Name<'a> {
    Atom(&'static StaticAtom),
    Fixed(&'static [u8]),
    User(&'a str),
}

impl Name<'_> {
    /// The key string. Can allocate (a birth, or the first mint of an atom):
    /// read the object and the value from their handles after this.
    fn key(self) -> *mut StringHeader {
        match self {
            // SAFETY: an image atom's string is immutable image data.
            Name::Atom(atom) => unsafe {
                crate::string::property_atom(atom.string) as *mut StringHeader
            },
            Name::Fixed(name) => crate::string::static_key_atom(name),
            Name::User(name) => js_string_from_bytes(name.as_ptr(), name.len() as u32),
        }
    }
}

fn get_prop(obj: &RuntimeHandle<'_>, name: Name<'_>) -> f64 {
    let key = name.key();
    let Some(obj) = object_ptr(obj.get_nanbox_f64()) else {
        return TAG_UNDEFINED_F64;
    };
    js_object_get_field_by_name_f64(obj, key)
}

fn get_bool_prop(obj: &RuntimeHandle<'_>, atom: &'static StaticAtom) -> Option<bool> {
    match get_prop(obj, Name::Atom(atom)).to_bits() {
        TAG_TRUE => Some(true),
        TAG_FALSE => Some(false),
        _ => None,
    }
}

/// `obj[name] = value` on an object of this file (`obj` a raw handle).
fn set_prop(obj: &RuntimeHandle<'_>, name: Name<'_>, value: &RuntimeHandle<'_>) {
    let key = name.key();
    js_object_set_field_by_name(obj.get_raw_mut_ptr(), key, value.get_nanbox_f64());
}

/// Whether the object `obj` reads (after the key is born) owns `name`.
fn has_own(obj: impl Fn() -> Option<*const ObjectHeader>, name: Name<'_>) -> bool {
    let key = name.key();
    let Some(obj) = obj() else {
        return false;
    };
    unsafe { crate::object::own_key_present(obj as *mut ObjectHeader, key) }
}

fn string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn boxed_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(JSValue::pointer(ptr).bits())
}

/// Whether `value` is a string (heap or inline) with exactly the bytes
/// `want`; no allocation.
fn string_value_is(value: f64, want: &[u8]) -> bool {
    crate::string::with_string_value_bytes(value, |bytes| bytes == want).unwrap_or(false)
}

#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    thread_local! {
        static STALE_DEFAULT: Cell<bool> = const { Cell::new(false) };
    }

    /// Sabotage twin of the defaults' roots: apply each option's default
    /// from the raw value read before later descriptors ran.
    pub(crate) fn set_stale_default(on: bool) {
        STALE_DEFAULT.with(|c| c.set(on));
    }

    pub(super) fn stale_default() -> bool {
        STALE_DEFAULT.with(Cell::get)
    }
}

fn object_ptr(value: f64) -> Option<*const ObjectHeader> {
    let ptr = heap_ptr_object(value)?;
    Some(ptr as *const ObjectHeader)
}

fn heap_ptr_with_gc_type(value: f64, expected_type: u8) -> Option<*const u8> {
    let jsvalue = JSValue::from_bits(value.to_bits());
    if !jsvalue.is_pointer() {
        return None;
    }
    let ptr = jsvalue.as_pointer::<u8>();
    let gc_header = unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize) }?;
    if gc_header.obj_type == expected_type {
        Some(ptr)
    } else {
        None
    }
}

fn heap_ptr_object(value: f64) -> Option<*const u8> {
    let jsvalue = JSValue::from_bits(value.to_bits());
    if !jsvalue.is_pointer() {
        return None;
    }
    let ptr = jsvalue.as_pointer::<u8>();
    let gc_header = unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize) }?;
    if crate::gc_type_is_object!(gc_header.obj_type) {
        Some(ptr)
    } else {
        None
    }
}

fn array_ptr(value: f64) -> Option<*const crate::array::ArrayHeader> {
    let ptr = heap_ptr_with_gc_type(value, crate::gc_array_type_pat!())?;
    Some(ptr as *const crate::array::ArrayHeader)
}

fn is_nullish(value: f64) -> bool {
    let jsvalue = JSValue::from_bits(value.to_bits());
    jsvalue.is_undefined() || jsvalue.is_null()
}

fn throw_invalid_arg_type(prefix: &str, value: f64) -> ! {
    let message = format!(
        "{prefix}. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_invalid_union_type(property: &str, value: f64) -> ! {
    let message = format!(
        "The \"{property}\" property must be ('string|boolean'). Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_invalid_arg_value_single_char(property: &str, value: &str) -> ! {
    let message = format!(
        "The property '{property}' must be a single character. Received '{}'",
        value
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

fn string_ptr_from_value(value: f64) -> Option<*const StringHeader> {
    let ptr = js_string_materialize_to_heap(value);
    if ptr.is_null() {
        None
    } else {
        Some(ptr as *const StringHeader)
    }
}

fn string_from_value(value: f64) -> Option<String> {
    crate::string::with_string_value_bytes(value, |bytes| {
        String::from_utf8_lossy(bytes).into_owned()
    })
}

fn throw_unknown_option(raw_name: &str) -> ! {
    throw_parse_args_error(
        "ERR_PARSE_ARGS_UNKNOWN_OPTION",
        &format!("Unknown option '{raw_name}'"),
    )
}

fn throw_invalid_option_value(raw_name: &str) -> ! {
    throw_parse_args_error(
        "ERR_PARSE_ARGS_INVALID_OPTION_VALUE",
        &format!("Invalid option value for '{raw_name}'"),
    )
}

fn throw_parse_args_error(code: &'static str, message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

trait JSValueBits {
    fn as_f64_bits(self) -> f64;
}

impl JSValueBits for JSValue {
    fn as_f64_bits(self) -> f64 {
        f64::from_bits(self.bits())
    }
}
