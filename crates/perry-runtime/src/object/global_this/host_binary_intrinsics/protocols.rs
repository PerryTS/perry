//! Observable binary protocols with explicit receivers and current store operations.
use super::*;
fn raw(value: f64) -> usize {
    (value.to_bits() & POINTER_MASK) as usize
}
fn count(value: f64) -> usize {
    unsafe { crate::buffer::store::length(raw(value)) }
}
fn validate(value: f64, family_id: u32) {
    if family(value) != Some(family_id)
        || crate::buffer::is_detached_buffer(raw(value))
        || unsafe { crate::buffer::store::out_of_bounds(raw(value)) }
    {
        fail(b"Binary method called on incompatible, detached or out-of-bounds receiver")
    }
}
fn element(value: f64, index: usize) -> f64 {
    if crate::buffer::is_detached_buffer(raw(value)) || index >= count(value) {
        undefined()
    } else {
        unsafe {
            crate::typedarray::load_at(
                raw(value) as *const crate::typedarray::TypedArrayHeader,
                index,
            )
        }
    }
}
fn arg(args: &[crate::gc::RuntimeHandle<'_>], i: usize) -> f64 {
    args.get(i).map_or_else(undefined, |v| v.get_nanbox_f64())
}
fn integer(value: f64) -> f64 {
    let n = number(value);
    if n.is_nan() || n == 0.0 {
        0.0
    } else {
        n.trunc()
    }
}
fn relative(value: f64, len: usize) -> usize {
    let n = integer(value);
    if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        n.min(len as f64) as usize
    }
}
fn default_constructor(closure: *const ClosureHeader, family_id: u32) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(boxed(closure as usize));
    let proto = scope.root_nanbox_f64(
        intrinsic_default_prototype(owner.get_nanbox_f64(), 100 + family_id)
            .unwrap_or_else(|| fail(b"Binary method lacks its native creation-realm prototype")),
    );
    proto.get_nanbox_f64()
}
fn species_constructor(owner: f64, default: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let default = scope.root_nanbox_f64(default);
    let ctor = scope.root_nanbox_f64(named(owner.get_nanbox_f64(), "constructor"));
    if ctor.get_nanbox_u64() == TAG_UNDEFINED {
        return default.get_nanbox_f64();
    }
    if !object(ctor.get_nanbox_f64()) {
        fail(b"Binary constructor property is not an object")
    }
    let species = scope.root_nanbox_f64(get(ctor.get_nanbox_f64(), symbol("species")));
    let selected = if matches!(species.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
        default.get_nanbox_f64()
    } else {
        species.get_nanbox_f64()
    };
    if !crate::object::class_registry::js_value_is_constructor(selected) {
        fail(b"Binary species is not a constructor")
    }
    selected
}
fn construct(ctor: f64, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_new_function_construct_with_new_target(
            ctor,
            args.as_ptr(),
            args.len(),
            ctor,
        )
    }
}
/// TypedArrayCreate's ValidateTypedArray: any element type (Uint8Array is
/// family 15, the other brands 45..=55), not detached, in bounds.
fn is_valid_typed_array(value: f64) -> bool {
    family(value).is_some_and(|f| f == 15 || super::is_typed_brand_family(f))
        && !crate::buffer::is_detached_buffer(raw(value))
        && !unsafe { crate::buffer::store::out_of_bounds(raw(value)) }
}
fn create(ctor: f64, args: &[f64], minimum: usize) -> f64 {
    let scope = RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(construct(ctor, args));
    if !is_valid_typed_array(result.get_nanbox_f64()) {
        fail(b"TypedArray.from/of constructor did not return a TypedArray")
    }
    if count(result.get_nanbox_f64()) < minimum {
        fail(b"TypedArray constructor returned insufficient storage")
    }
    result.get_nanbox_f64()
}
pub(super) extern "C" fn array_buffer_slice(
    closure: *const ClosureHeader,
    this: JsThis,
    start: f64,
    end: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let start = scope.root_nanbox_f64(start);
    let end = scope.root_nanbox_f64(end);
    validate(owner.get_nanbox_f64(), 14);
    let len = count(owner.get_nanbox_f64());
    let first = relative(start.get_nanbox_f64(), len);
    let last = if end.get_nanbox_u64() == TAG_UNDEFINED {
        len
    } else {
        relative(end.get_nanbox_f64(), len)
    };
    let new_len = last.saturating_sub(first);
    let default = scope.root_nanbox_f64(default_constructor(closure, 14));
    let ctor = scope.root_nanbox_f64(species_constructor(
        owner.get_nanbox_f64(),
        default.get_nanbox_f64(),
    ));
    let result = scope.root_nanbox_f64(construct(ctor.get_nanbox_f64(), &[new_len as f64]));
    validate(result.get_nanbox_f64(), 14);
    if result.get_nanbox_u64() == owner.get_nanbox_u64() || count(result.get_nanbox_f64()) < new_len
    {
        fail(b"Invalid ArrayBuffer species result")
    }
    validate(owner.get_nanbox_f64(), 14);
    let copy_len = new_len.min(count(owner.get_nanbox_f64()).saturating_sub(first));
    for i in 0..copy_len {
        let byte = crate::buffer::js_buffer_get(
            raw(owner.get_nanbox_f64()) as *const crate::buffer::BufferHeader,
            (first + i) as i32,
        );
        crate::buffer::js_buffer_set(
            raw(result.get_nanbox_f64()) as *mut crate::buffer::BufferHeader,
            i as i32,
            byte,
        )
    }
    result.get_nanbox_f64()
}
pub(crate) extern "C" fn typed_from(
    _closure: *const ClosureHeader,
    this: JsThis,
    source: f64,
    mapper: f64,
    this_arg: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(this.as_f64());
    let source = scope.root_nanbox_f64(source);
    let mapper = scope.root_nanbox_f64(mapper);
    let this_arg = scope.root_nanbox_f64(this_arg);
    if !crate::object::class_registry::js_value_is_constructor(ctor.get_nanbox_f64()) {
        fail(b"TypedArray.from receiver is not a constructor")
    }
    let mapped = mapper.get_nanbox_u64() != TAG_UNDEFINED;
    if mapped && !crate::object::value_is_callable(mapper.get_nanbox_f64()) {
        fail(b"TypedArray.from mapper is not callable")
    }
    if matches!(source.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
        fail(b"TypedArray.from source is null or undefined")
    }
    let source = scope.root_nanbox_f64(if object(source.get_nanbox_f64()) {
        source.get_nanbox_f64()
    } else {
        crate::object::js_object_coerce(source.get_nanbox_f64())
    });
    let method = scope.root_nanbox_f64(get(source.get_nanbox_f64(), symbol("iterator")));
    if !matches!(method.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
        let values = iterator_values(&scope, source.get_nanbox_f64(), method.get_nanbox_f64());
        let result = scope.root_nanbox_f64(create(
            ctor.get_nanbox_f64(),
            &[values.len() as f64],
            values.len(),
        ));
        for (i, value) in values.iter().enumerate() {
            let value = if mapped {
                invoke(
                    mapper.get_nanbox_f64(),
                    this_arg.get_nanbox_f64(),
                    &[value.get_nanbox_f64(), i as f64],
                )
            } else {
                value.get_nanbox_f64()
            };
            write(result.get_nanbox_f64(), i, value)
        }
        return result.get_nanbox_f64();
    }
    let len = length(named(source.get_nanbox_f64(), "length"));
    let result = scope.root_nanbox_f64(create(ctor.get_nanbox_f64(), &[len as f64], len as usize));
    for i in 0..len {
        let key = scope.root_nanbox_f64(text(&i.to_string()));
        let value = scope.root_nanbox_f64(get(source.get_nanbox_f64(), key.get_nanbox_f64()));
        let value = if mapped {
            invoke(
                mapper.get_nanbox_f64(),
                this_arg.get_nanbox_f64(),
                &[value.get_nanbox_f64(), i as f64],
            )
        } else {
            value.get_nanbox_f64()
        };
        write(result.get_nanbox_f64(), i as usize, value)
    }
    result.get_nanbox_f64()
}
pub(crate) extern "C" fn typed_of(_closure: *const ClosureHeader, this: JsThis, rest: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(this.as_f64());
    let rest = scope.root_nanbox_f64(rest);
    if !crate::object::class_registry::js_value_is_constructor(ctor.get_nanbox_f64()) {
        fail(b"TypedArray.of receiver is not a constructor")
    }
    let array = (rest.get_nanbox_u64() & POINTER_MASK) as *const crate::array::ArrayHeader;
    let len = crate::array::js_array_length(array);
    let result = scope.root_nanbox_f64(create(ctor.get_nanbox_f64(), &[len as f64], len as usize));
    for i in 0..len {
        let array = (rest.get_nanbox_u64() & POINTER_MASK) as *const crate::array::ArrayHeader;
        let value = crate::array::js_array_get_f64(array, i);
        write(result.get_nanbox_f64(), i as usize, value)
    }
    result.get_nanbox_f64()
}

/// Native callback methods carry thisArg explicitly; the standalone loops retain
/// their existing public ABI and direct-call optimization.
pub(super) fn dispatch(
    closure: *const ClosureHeader,
    this: JsThis,
    method: &str,
    args: &[f64],
) -> Option<f64> {
    let recognized = matches!(
        method,
        "map"
            | "filter"
            | "every"
            | "some"
            | "forEach"
            | "find"
            | "findIndex"
            | "findLast"
            | "findLastIndex"
            | "reduce"
            | "reduceRight"
            | "slice"
            | "subarray"
            | "sort"
            | "toSorted"
            | "toReversed"
            | "with"
            | "toLocaleString"
            | "at"
            | "includes"
            | "indexOf"
            | "lastIndexOf"
            | "join"
            | "reverse"
            | "copyWithin"
            | "fill"
            | "set"
    );
    if !recognized {
        return None;
    }
    // These native algorithms are Uint8Array's (ToNumber + uint8 stores). The
    // other element types keep the shared runtime's per-kind implementations.
    if family(this.as_f64()).is_some_and(super::is_typed_brand_family) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let function = scope.root_raw_const_ptr(closure);
    let owner = scope.root_nanbox_f64(this.as_f64());
    let args = scope.root_nanbox_f64_slice(args);
    validate(owner.get_nanbox_f64(), 15);
    let len = count(owner.get_nanbox_f64());
    let result = match method {
        "at" => {
            let n = integer(arg(&args, 0));
            let n = if n < 0.0 { len as f64 + n } else { n };
            if n < 0.0 || n >= len as f64 {
                undefined()
            } else {
                element(owner.get_nanbox_f64(), n as usize)
            }
        }
        "includes" | "indexOf" | "lastIndexOf" => {
            let backwards = method == "lastIndexOf";
            let search = scope.root_nanbox_f64(arg(&args, 0));
            let mut answer = if method == "includes" {
                f64::from_bits(crate::value::TAG_FALSE)
            } else {
                -1.0
            };
            if len > 0 {
                let n = if backwards && args.len() < 2 {
                    len as f64 - 1.0
                } else {
                    integer(arg(&args, 1))
                };
                let start = if n < 0.0 { len as f64 + n } else { n };
                for step in 0..len {
                    let at = if backwards {
                        start.min(len as f64 - 1.0) - step as f64
                    } else {
                        start.max(0.0) + step as f64
                    };
                    if at < 0.0 || at >= len as f64 {
                        break;
                    }
                    let value = element(owner.get_nanbox_f64(), at as usize);
                    let wanted = search.get_nanbox_f64();
                    let equal = if JSValue::from_bits(value.to_bits()).is_number()
                        && JSValue::from_bits(wanted.to_bits()).is_number()
                    {
                        value == wanted
                            || (method == "includes" && value.is_nan() && wanted.is_nan())
                    } else {
                        value.to_bits() == wanted.to_bits()
                    };
                    if equal {
                        answer = if method == "includes" {
                            f64::from_bits(crate::value::TAG_TRUE)
                        } else {
                            at
                        };
                        break;
                    }
                }
            }
            answer
        }
        "reverse" => {
            for i in 0..len / 2 {
                let left = element(owner.get_nanbox_f64(), i);
                let right = element(owner.get_nanbox_f64(), len - 1 - i);
                write(owner.get_nanbox_f64(), i, right);
                write(owner.get_nanbox_f64(), len - 1 - i, left)
            }
            owner.get_nanbox_f64()
        }
        "copyWithin" => {
            let target = relative(arg(&args, 0), len);
            let start = relative(arg(&args, 1), len);
            let end = if arg(&args, 2).to_bits() == TAG_UNDEFINED {
                len
            } else {
                relative(arg(&args, 2), len)
            };
            let amount = end.saturating_sub(start).min(len.saturating_sub(target));
            if amount > 0 {
                validate(owner.get_nanbox_f64(), 15);
                let values: Vec<_> = (0..amount)
                    .map(|i| element(owner.get_nanbox_f64(), start + i))
                    .collect();
                for (i, value) in values.into_iter().enumerate() {
                    write(owner.get_nanbox_f64(), target + i, value)
                }
            }
            owner.get_nanbox_f64()
        }
        "fill" => {
            let value = number(arg(&args, 0));
            let start = relative(arg(&args, 1), len);
            let end = if arg(&args, 2).to_bits() == TAG_UNDEFINED {
                len
            } else {
                relative(arg(&args, 2), len)
            };
            validate(owner.get_nanbox_f64(), 15);
            for i in start..end {
                write(owner.get_nanbox_f64(), i, value)
            }
            owner.get_nanbox_f64()
        }
        "set" => {
            let offset = integer(arg(&args, 1));
            if offset < 0.0 {
                range(b"TypedArray set offset is negative")
            }
            let source = scope.root_nanbox_f64(arg(&args, 0));
            if family(source.get_nanbox_f64()) == Some(15) {
                validate(source.get_nanbox_f64(), 15);
                validate(owner.get_nanbox_f64(), 15);
                let source_len = count(source.get_nanbox_f64());
                if offset + source_len as f64 > count(owner.get_nanbox_f64()) as f64 {
                    range(b"TypedArray set source exceeds destination")
                }
                let values: Vec<_> = (0..source_len)
                    .map(|i| element(source.get_nanbox_f64(), i))
                    .collect();
                for (i, value) in values.into_iter().enumerate() {
                    write(owner.get_nanbox_f64(), offset as usize + i, value)
                }
            } else {
                if matches!(source.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
                    fail(b"TypedArray set source is null or undefined")
                }
                let source_len = length(named(source.get_nanbox_f64(), "length"));
                if offset + source_len as f64 > len as f64 {
                    range(b"TypedArray set source exceeds destination")
                }
                for i in 0..source_len {
                    let key = scope.root_nanbox_f64(text(&i.to_string()));
                    let value = get(source.get_nanbox_f64(), key.get_nanbox_f64());
                    write(owner.get_nanbox_f64(), offset as usize + i as usize, value)
                }
            }
            undefined()
        }
        "join" => {
            let separator = scope.root_nanbox_f64(if arg(&args, 0).to_bits() == TAG_UNDEFINED {
                text(",")
            } else {
                string_value(arg(&args, 0))
            });
            let mut output = scope.root_nanbox_f64(text(""));
            for i in 0..len {
                if i > 0 {
                    output = scope.root_nanbox_f64(crate::string::js_string_concat_box(
                        output.get_nanbox_f64(),
                        separator.get_nanbox_f64(),
                    ))
                }
                let value = element(owner.get_nanbox_f64(), i);
                if !matches!(value.to_bits(), TAG_NULL | TAG_UNDEFINED) {
                    let value = scope.root_nanbox_f64(string_value(value));
                    output = scope.root_nanbox_f64(crate::string::js_string_concat_box(
                        output.get_nanbox_f64(),
                        value.get_nanbox_f64(),
                    ))
                }
            }
            output.get_nanbox_f64()
        }

        "map" | "filter" | "every" | "some" | "forEach" | "find" | "findIndex" | "findLast"
        | "findLastIndex" | "reduce" | "reduceRight" => {
            let callback = scope.root_nanbox_f64(arg(&args, 0));
            if !crate::object::value_is_callable(callback.get_nanbox_f64()) {
                fail(b"TypedArray callback is not callable")
            }
            let reducing = matches!(method, "reduce" | "reduceRight");
            let receiver =
                scope.root_nanbox_f64(if reducing { undefined() } else { arg(&args, 1) });
            let mut accumulator = scope.root_nanbox_f64(if reducing && args.len() > 1 {
                arg(&args, 1)
            } else {
                undefined()
            });
            let mut initialized = !reducing || args.len() > 1;
            let output = if method == "map" {
                let default = scope
                    .root_nanbox_f64(function.with_const_ptr(|raw| default_constructor(raw, 15)));
                let species = scope.root_nanbox_f64(species_constructor(
                    owner.get_nanbox_f64(),
                    default.get_nanbox_f64(),
                ));
                Some(scope.root_nanbox_f64(create(species.get_nanbox_f64(), &[len as f64], len)))
            } else {
                None
            };
            let mut selected = crate::gc::RootedSlice::new();
            let reversed = matches!(method, "findLast" | "findLastIndex" | "reduceRight");
            let mut answer = match method {
                "every" => f64::from_bits(crate::value::TAG_TRUE),
                "some" => f64::from_bits(crate::value::TAG_FALSE),
                "findIndex" | "findLastIndex" => -1.0,
                _ => undefined(),
            };
            for step in 0..len {
                let i = if reversed { len - 1 - step } else { step };
                let value = scope.root_nanbox_f64(element(owner.get_nanbox_f64(), i));
                if reducing && !initialized {
                    accumulator = scope.root_nanbox_f64(value.get_nanbox_f64());
                    initialized = true;
                    continue;
                }
                let call_args = if reducing {
                    vec![
                        accumulator.get_nanbox_f64(),
                        value.get_nanbox_f64(),
                        i as f64,
                        owner.get_nanbox_f64(),
                    ]
                } else {
                    vec![value.get_nanbox_f64(), i as f64, owner.get_nanbox_f64()]
                };
                let returned = scope.root_nanbox_f64(invoke(
                    callback.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                    &call_args,
                ));
                let truthy = crate::value::js_is_truthy(returned.get_nanbox_f64()) != 0;
                match method {
                    "map" => write(
                        output.as_ref().unwrap().get_nanbox_f64(),
                        i,
                        returned.get_nanbox_f64(),
                    ),
                    "filter" => {
                        if truthy {
                            selected.push(scope.root_nanbox_f64(value.get_nanbox_f64()))
                        }
                    }
                    "every" if !truthy => {
                        answer = f64::from_bits(crate::value::TAG_FALSE);
                        break;
                    }
                    "some" if truthy => {
                        answer = f64::from_bits(crate::value::TAG_TRUE);
                        break;
                    }
                    "find" | "findLast" if truthy => {
                        answer = value.get_nanbox_f64();
                        break;
                    }
                    "findIndex" | "findLastIndex" if truthy => {
                        answer = i as f64;
                        break;
                    }
                    "reduce" | "reduceRight" => {
                        accumulator = scope.root_nanbox_f64(returned.get_nanbox_f64())
                    }
                    _ => {}
                }
            }
            if reducing {
                if !initialized {
                    fail(b"Reduce of empty TypedArray with no initial value")
                }
                accumulator.get_nanbox_f64()
            } else if method == "map" {
                output.as_ref().unwrap().get_nanbox_f64()
            } else if method == "filter" {
                let default = scope
                    .root_nanbox_f64(function.with_const_ptr(|raw| default_constructor(raw, 15)));
                let species = scope.root_nanbox_f64(species_constructor(
                    owner.get_nanbox_f64(),
                    default.get_nanbox_f64(),
                ));
                let out = scope.root_nanbox_f64(create(
                    species.get_nanbox_f64(),
                    &[selected.len() as f64],
                    selected.len(),
                ));
                for (i, v) in selected.iter().enumerate() {
                    write(out.get_nanbox_f64(), i, v.get_nanbox_f64())
                }
                out.get_nanbox_f64()
            } else {
                answer
            }
        }
        "slice" | "subarray" => {
            let first = relative(arg(&args, 0), len);
            let last = if arg(&args, 1).to_bits() == TAG_UNDEFINED {
                len
            } else {
                relative(arg(&args, 1), len)
            };
            let count = last.saturating_sub(first);
            let default =
                scope.root_nanbox_f64(function.with_const_ptr(|raw| default_constructor(raw, 15)));
            let species = scope.root_nanbox_f64(species_constructor(
                owner.get_nanbox_f64(),
                default.get_nanbox_f64(),
            ));
            if method == "subarray" {
                let backing = scope.root_nanbox_f64(boxed(
                    crate::typedarray_view::js_typed_array_backing_buffer(
                        raw(owner.get_nanbox_f64()) as *const crate::typedarray::TypedArrayHeader,
                    ) as usize,
                ));
                let offset =
                    crate::typedarray_view::js_typed_array_byte_offset(
                        raw(owner.get_nanbox_f64()) as *const crate::typedarray::TypedArrayHeader
                    ) as usize
                        + first;
                let tracking = unsafe {
                    (*crate::buffer::store::header(raw(owner.get_nanbox_f64())))._reserved
                        & crate::codegen_abi::BYTES_LENGTH_TRACKING
                        != 0
                };
                if tracking && arg(&args, 1).to_bits() == TAG_UNDEFINED {
                    create(
                        species.get_nanbox_f64(),
                        &[backing.get_nanbox_f64(), offset as f64],
                        0,
                    )
                } else {
                    create(
                        species.get_nanbox_f64(),
                        &[backing.get_nanbox_f64(), offset as f64, count as f64],
                        0,
                    )
                }
            } else {
                let out =
                    scope.root_nanbox_f64(create(species.get_nanbox_f64(), &[count as f64], count));
                if count > 0 {
                    validate(owner.get_nanbox_f64(), 15)
                }
                // Species may return an overlapping view; snapshot before any
                // destination stores, retaining main's shared-backing semantics.
                let values: Vec<_> = (0..count)
                    .map(|i| element(owner.get_nanbox_f64(), first + i))
                    .collect();
                for (i, value) in values.into_iter().enumerate() {
                    write(out.get_nanbox_f64(), i, value)
                }
                out.get_nanbox_f64()
            }
        }
        "sort" | "toSorted" => {
            let comparator = scope.root_nanbox_f64(arg(&args, 0));
            if comparator.get_nanbox_u64() != TAG_UNDEFINED
                && !crate::object::value_is_callable(comparator.get_nanbox_f64())
            {
                fail(b"TypedArray comparator is not callable")
            }
            let mut values: Vec<f64> = (0..len)
                .map(|i| element(owner.get_nanbox_f64(), i))
                .collect();
            if comparator.get_nanbox_u64() == TAG_UNDEFINED {
                values.sort_by(crate::typedarray::typed_array_default_number_cmp);
            } else {
                // Uint8 elements: every word is a number, never a reference.
                let mut sorted = Vec::new();
                unsafe {
                    crate::array::sort_lanes(
                        len,
                        &mut |lanes| {
                            for (lane, value) in lanes.iter_mut().zip(&values) {
                                *lane = value.to_bits();
                            }
                        },
                        &mut |a, b| {
                            let args = [f64::from_bits(a), f64::from_bits(b)];
                            let order =
                                number(invoke(comparator.get_nanbox_f64(), undefined(), &args));
                            order <= 0.0 || order.is_nan()
                        },
                        &mut |lanes| sorted.extend(lanes.iter().map(|&bits| f64::from_bits(bits))),
                    );
                }
                values = sorted;
            }
            let out = if method == "sort" {
                owner.get_nanbox_f64()
            } else {
                let proto = scope.root_nanbox_f64(
                    intrinsic_default_prototype(
                        function.with_const_ptr(|raw: *const ClosureHeader| boxed(raw as usize)),
                        15,
                    )
                    .unwrap_or_else(|| fail(b"TypedArray method realm missing")),
                );
                fresh_u8(len as u32, proto.get_nanbox_f64())
            };
            let out = scope.root_nanbox_f64(out);
            for (i, v) in values.into_iter().enumerate() {
                write(out.get_nanbox_f64(), i, v)
            }
            out.get_nanbox_f64()
        }
        "toReversed" | "with" => {
            let at = if method == "with" {
                let n = integer(arg(&args, 0));
                let n = if n < 0.0 { len as f64 + n } else { n };
                Some(n)
            } else {
                None
            };
            let replacement = if at.is_some() {
                number(arg(&args, 1))
            } else {
                0.0
            };
            let at = at.map(|n| {
                if !n.is_finite()
                    || n < 0.0
                    || crate::buffer::is_detached_buffer(raw(owner.get_nanbox_f64()))
                    || n >= count(owner.get_nanbox_f64()) as f64
                {
                    range(b"Invalid TypedArray replacement index")
                }
                n as usize
            });
            let proto = scope.root_nanbox_f64(
                intrinsic_default_prototype(
                    function.with_const_ptr(|raw: *const ClosureHeader| boxed(raw as usize)),
                    15,
                )
                .unwrap_or_else(|| fail(b"TypedArray method realm missing")),
            );
            let out = scope.root_nanbox_f64(fresh_u8(len as u32, proto.get_nanbox_f64()));
            for i in 0..len {
                let value = if at == Some(i) {
                    replacement
                } else {
                    element(
                        owner.get_nanbox_f64(),
                        if method == "toReversed" {
                            len - i - 1
                        } else {
                            i
                        },
                    )
                };
                write(out.get_nanbox_f64(), i, value)
            }
            out.get_nanbox_f64()
        }
        "toLocaleString" => {
            let proto = scope.root_nanbox_f64(
                intrinsic_default_prototype(
                    function.with_const_ptr(|raw: *const ClosureHeader| boxed(raw as usize)),
                    29,
                )
                .unwrap_or_else(|| fail(b"TypedArray lacks native Number prototype")),
            );
            let comma = scope.root_nanbox_f64(text(","));
            let mut output = scope.root_nanbox_f64(text(""));
            for i in 0..len {
                if i > 0 {
                    output = scope.root_nanbox_f64(crate::string::js_string_concat_box(
                        output.get_nanbox_f64(),
                        comma.get_nanbox_f64(),
                    ))
                }
                let value = scope.root_nanbox_f64(element(owner.get_nanbox_f64(), i));
                if matches!(value.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
                    continue;
                }
                let method = scope.root_nanbox_f64(named(proto.get_nanbox_f64(), "toLocaleString"));
                let localized = scope.root_nanbox_f64(invoke(
                    method.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                    &[arg(&args, 0), arg(&args, 1)],
                ));
                let text = scope.root_nanbox_f64(string_value(localized.get_nanbox_f64()));
                output = scope.root_nanbox_f64(crate::string::js_string_concat_box(
                    output.get_nanbox_f64(),
                    text.get_nanbox_f64(),
                ))
            }
            output.get_nanbox_f64()
        }
        _ => unreachable!(),
    };
    Some(result)
}

/// ECMA-262 ToString: main's abstract coercion (ToPrimitive hint string; a
/// Symbol, also one returned by ToPrimitive, throws a TypeError).
fn string_value(value: f64) -> f64 {
    crate::builtins::reject_symbol_to_string(value);
    crate::value::js_nanbox_string(crate::builtins::js_template_string_coerce(value) as i64)
}

pub(super) extern "C" fn array_buffer_resize(
    closure: *const ClosureHeader,
    this: JsThis,
    new_length: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let input = scope.root_nanbox_f64(new_length);
    if family(owner.get_nanbox_f64()) != Some(14)
        || !crate::buffer::is_resizable_buffer(raw(owner.get_nanbox_f64()))
    {
        fail(b"ArrayBuffer resize requires a resizable ArrayBuffer")
    }
    let len = index(input.get_nanbox_f64());
    super::super::typed_array::array_buffer_resize_thunk(
        closure,
        JsThis::from_f64(owner.get_nanbox_f64()),
        len as f64,
    )
}
fn transfer(closure: *const ClosureHeader, this: JsThis, new_length: f64, fixed: bool) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let input = scope.root_nanbox_f64(new_length);
    if family(owner.get_nanbox_f64()) != Some(14) {
        fail(b"ArrayBuffer transfer requires an ArrayBuffer")
    }
    let len = if input.get_nanbox_u64() == TAG_UNDEFINED {
        undefined()
    } else {
        index(input.get_nanbox_f64()) as f64
    };
    if fixed {
        super::super::typed_array::array_buffer_transfer_to_fixed_length_thunk(
            closure,
            JsThis::from_f64(owner.get_nanbox_f64()),
            len,
        )
    } else {
        super::super::typed_array::array_buffer_transfer_thunk(
            closure,
            JsThis::from_f64(owner.get_nanbox_f64()),
            len,
        )
    }
}
pub(super) extern "C" fn array_buffer_transfer(
    closure: *const ClosureHeader,
    this: JsThis,
    length: f64,
) -> f64 {
    transfer(closure, this, length, false)
}
pub(super) extern "C" fn array_buffer_transfer_fixed(
    closure: *const ClosureHeader,
    this: JsThis,
    length: f64,
) -> f64 {
    transfer(closure, this, length, true)
}

pub(super) fn codec(this: JsThis, method: &str, args: &[f64]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let args = scope.root_nanbox_f64_slice(args);
    validate(owner.get_nanbox_f64(), 15);
    if method.starts_with("setFrom") && !JSValue::from_bits(arg(&args, 0).to_bits()).is_any_string()
    {
        fail(b"Uint8Array codec input must be a String")
    }
    match method {
        "toBase64" => crate::value::js_nanbox_string(crate::buffer::js_u8_to_base64(
            raw(owner.get_nanbox_f64()) as i64,
            arg(&args, 0),
        ) as i64),
        "toHex" => crate::value::js_nanbox_string(crate::buffer::js_u8_to_hex(raw(
            owner.get_nanbox_f64()
        ) as i64) as i64),
        "setFromBase64" => crate::buffer::js_u8_set_from_base64(
            raw(owner.get_nanbox_f64()) as i64,
            arg(&args, 0).to_bits() as i64,
            arg(&args, 1),
        ),
        "setFromHex" => crate::buffer::js_u8_set_from_hex(
            raw(owner.get_nanbox_f64()) as i64,
            arg(&args, 0).to_bits() as i64,
        ),
        _ => unreachable!(),
    }
}
