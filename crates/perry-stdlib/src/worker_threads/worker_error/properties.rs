use super::*;
use perry_runtime::gc::RuntimeHandle;

/// The `[enumerable, configurable, writable]` of a property.
type Flags = [bool; 3];

#[derive(Default)]
pub(super) struct Properties {
    /// The properties of the error, inherited ones too, each with its index
    /// in `values`. `cause` has none: it travels as an error of its own.
    attrs: Vec<(String, Flags, Option<u32>)>,
    /// One array of all values, cloned at once: an object two properties
    /// share arrives as one object.
    values: Option<SerializedValue>,
    /// A `code` the native error answers without a property for it.
    code: Option<SerializedValue>,
    cause: Option<Box<Properties>>,
    circular: bool,
}

impl Properties {
    pub(super) fn restore(&self, value: f64) {
        let scope = RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        if self.circular {
            perry_runtime::object::js_object_set_prototype_of(
                value.get_nanbox_f64(),
                f64::from_bits(JSValue::null().bits()),
            );
            return;
        }
        if let Some(code) = &self.code {
            let code = scope.root_nanbox_f64(f64::from_bits(unsafe {
                deserialize_nanbox_on_current_thread(code)
            }));
            let key = js_string_from_bytes(b"code".as_ptr(), 4);
            perry_runtime::object::js_object_set_field_by_name(
                perry_runtime::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as *mut _,
                key,
                code.get_nanbox_f64(),
            );
        }
        if let Some(cause) = &self.cause {
            cause.restore(get_object_field_from_value(value.get_nanbox_f64(), "cause"));
        }
        let values = scope.root_nanbox_f64(match &self.values {
            Some(values) => f64::from_bits(unsafe { deserialize_nanbox_on_current_thread(values) }),
            None => js_undefined(),
        });
        for (key, [enumerable, configurable, writable], index) in &self.attrs {
            let property = scope.root_nanbox_f64(match index {
                Some(index) => perry_runtime::array::js_array_get_f64(
                    perry_runtime::value::js_nanbox_get_pointer(values.get_nanbox_f64())
                        as *const _,
                    *index,
                ),
                None => get_object_field_from_value(value.get_nanbox_f64(), key),
            });
            let descriptor = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
            set_object_field(
                descriptor.get_raw_mut_ptr(),
                "value",
                property.get_nanbox_f64(),
            );
            for (name, flag) in [
                ("enumerable", enumerable),
                ("configurable", configurable),
                ("writable", writable),
            ] {
                set_object_field(
                    descriptor.get_raw_mut_ptr(),
                    name,
                    f64::from_bits(JSValue::bool(*flag).bits()),
                );
            }
            let key = scope.root_nanbox_f64(string_value(key));
            perry_runtime::object::js_object_define_property(
                value.get_nanbox_f64(),
                key.get_nanbox_f64(),
                object_value(descriptor.get_raw_mut_ptr()),
            );
        }
    }
}

fn field(value: f64, key: &str) -> f64 {
    get_object_field_from_value(value, key)
}

fn has(value: f64, key: &str) -> bool {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(string_value(key));
    perry_runtime::object::js_object_has_own(value.get_nanbox_f64(), key.get_nanbox_f64()).to_bits()
        == JSValue::bool(true).bits()
}

fn type_of(value: f64) -> Option<String> {
    string_header_to_string(perry_runtime::builtins::js_value_typeof(value))
}

/// The built-in family of a value `Object.prototype.toString` calls an Error.
/// Both questions can run program code; what it throws answers no.
fn admitted_family(thrown: &RuntimeHandle<'_>) -> Option<&'static [u8]> {
    if type_of(thrown.get_nanbox_f64()).as_deref() != Some("object") {
        return None;
    }
    let tag = perry_runtime::exception::catch_js_throw(|| unsafe {
        perry_runtime::object::object_prototype_to_string(thrown.get_nanbox_f64())
    })
    .ok()?;
    if diagnostic_string(tag).as_deref() != Some(b"[object Error]") {
        return None;
    }
    perry_runtime::exception::catch_js_throw(|| error_family(thrown.get_nanbox_f64()))
        .ok()
        .flatten()
}

/// The clone of `values` as one array.
fn cloned_values(values: &[&RuntimeHandle<'_>]) -> Option<SerializedValue> {
    let scope = RuntimeHandleScope::new();
    let list = scope.root_raw_mut_ptr(perry_runtime::array::js_array_alloc(values.len() as u32));
    for value in values {
        list.set_raw_mut_ptr(perry_runtime::array::js_array_push_f64(
            list.get_raw_mut_ptr(),
            value.get_nanbox_f64(),
        ));
    }
    cloned_diagnostic(perry_runtime::value::js_nanbox_pointer(
        list.get_raw_mut_ptr::<perry_runtime::array::ArrayHeader>() as i64,
    ))
}

/// What the parent gets for `thrown`.
pub(super) fn project<'s>(
    thrown: &RuntimeHandle<'s>,
    scope: &'s RuntimeHandleScope,
    seen: &mut perry_runtime::gc::RootedSlice<'s>,
) -> Result<WorkerErrorMessage, ()> {
    match admitted_family(thrown) {
        Some(family) => project_error(thrown, family, scope, seen),
        None => Ok(WorkerErrorMessage {
            value: cloned_error(thrown.get_nanbox_f64()),
            properties: Properties::default(),
        }),
    }
}

/// An error of the built-in family of `thrown` with every String-keyed
/// property a clone can carry, whatever the type of its value. A function or
/// a Symbol is left out. `Err`: a value cannot be cloned, so the error cannot
/// be sent this way.
fn project_error<'s>(
    thrown: &RuntimeHandle<'s>,
    family: &'static [u8],
    scope: &'s RuntimeHandleScope,
    seen: &mut perry_runtime::gc::RootedSlice<'s>,
) -> Result<WorkerErrorMessage, ()> {
    if seen
        .iter()
        .any(|value| value.get_nanbox_u64() == thrown.get_nanbox_u64())
    {
        return Ok(WorkerErrorMessage {
            value: SerializedValue::Object {
                final_constfn: None,
                class_id: 0,
                parent_class_id: 0,
                fields: Vec::new(),
                keys: Some(Vec::new()),
            },
            properties: Properties {
                circular: true,
                ..Properties::default()
            },
        });
    }
    seen.push(scope.root_nanbox_f64(thrown.get_nanbox_f64()));
    let mut owners = perry_runtime::gc::RootedSlice::new();
    let mut owner = scope.root_nanbox_f64(thrown.get_nanbox_f64());
    while owner.get_nanbox_u64() != JSValue::null().bits() && !is_undefined(owner.get_nanbox_f64())
    {
        if owners
            .iter()
            .any(|prior: &RuntimeHandle<'_>| prior.get_nanbox_u64() == owner.get_nanbox_u64())
        {
            break;
        }
        owners.push(scope.root_nanbox_f64(owner.get_nanbox_f64()));
        owner = scope.root_nanbox_f64(
            perry_runtime::exception::catch_js_throw(|| {
                perry_runtime::object::js_object_get_prototype_of(owner.get_nanbox_f64())
            })
            .map_err(|_| ())?,
        );
    }
    // A later owner's property replaces the one it shadows; `None` marks the
    // cause.
    let mut found_keep = perry_runtime::gc::RootedSlice::new();
    let mut found: Vec<(String, Flags, Option<RuntimeHandle<'s>>)> = Vec::new();
    let mut cause = None;
    let mut properties = Properties::default();
    let mut code_seen = false;
    // Enumerate each owner only after its ancestors: a getter may change
    // the descendant's keys, descriptors, or diagnostic values.
    for owner in owners.iter().rev() {
        let names = scope.root_nanbox_f64(
            perry_runtime::exception::catch_js_throw(|| {
                perry_runtime::object::js_object_get_own_property_names(owner.get_nanbox_f64())
            })
            .map_err(|_| ())?,
        );
        let len = perry_runtime::array::js_array_length(
            perry_runtime::value::js_nanbox_get_pointer(names.get_nanbox_f64()) as *const _,
        );
        for index in 0..len {
            let key = scope.root_nanbox_f64(perry_runtime::array::js_array_get_f64(
                perry_runtime::value::js_nanbox_get_pointer(names.get_nanbox_f64()) as *const _,
                index,
            ));
            let name = string_value_to_string(key.get_nanbox_f64()).unwrap_or_default();
            // A descriptor that cannot be read is a property left out.
            let Ok(descriptor) = perry_runtime::exception::catch_js_throw(|| {
                perry_runtime::object::js_object_get_own_property_descriptor(
                    owner.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                )
            }) else {
                continue;
            };
            let descriptor = scope.root_nanbox_f64(descriptor);
            if is_undefined(descriptor.get_nanbox_f64()) {
                continue;
            }
            code_seen |= name == "code";
            let accessor = has(descriptor.get_nanbox_f64(), "get");
            let flags = ["enumerable", "configurable", "writable"].map(|key| {
                perry_runtime::value::js_is_truthy(field(descriptor.get_nanbox_f64(), key)) != 0
            });
            let getter = scope.root_nanbox_f64(field(descriptor.get_nanbox_f64(), "get"));
            let value = if accessor && !is_undefined(getter.get_nanbox_f64()) && name != "__proto__"
            {
                match perry_runtime::exception::catch_js_throw(|| unsafe {
                    perry_runtime::closure::call_value(
                        getter.get_nanbox_f64(),
                        perry_runtime::closure::JsThis::from_f64(thrown.get_nanbox_f64()),
                        &[],
                    )
                }) {
                    Ok(value) => scope.root_nanbox_f64(value),
                    Err(_) if name == "cause" => return Err(()),
                    Err(_) => continue,
                }
            } else if accessor {
                if name == "cause" {
                    return Err(());
                }
                continue;
            } else {
                scope.root_nanbox_f64(field(descriptor.get_nanbox_f64(), "value"))
            };
            let value = if name == "cause" {
                let child = if let Some(family) = admitted_family(&value) {
                    Some(
                        project_error(&value, family, scope, seen).unwrap_or_else(|()| {
                            WorkerErrorMessage {
                                value: cloned_error(value.get_nanbox_f64()),
                                properties: Properties::default(),
                            }
                        }),
                    )
                } else {
                    cloned_diagnostic(value.get_nanbox_f64()).map(|value| WorkerErrorMessage {
                        value,
                        properties: Properties::default(),
                    })
                };
                let Some(child) = child else { continue };
                cause = Some(Box::new(child.value));
                properties.cause = Some(Box::new(child.properties));
                None
            } else if matches!(
                type_of(value.get_nanbox_f64()).as_deref(),
                Some("function" | "symbol")
            ) {
                continue;
            } else {
                Some(value)
            };
            if let Some(value) = &value {
                found_keep.push(value.dup());
            }
            match found.iter_mut().find(|(key, ..)| *key == name) {
                Some(entry) => *entry = (name, flags, value),
                None => found.push((name, flags, value)),
            }
        }
    }
    // The values are cloned when every getter has run: a later one can still
    // change an object an earlier property holds.
    let sent: Vec<_> = found
        .iter()
        .filter_map(|(_, _, value)| value.as_ref())
        .collect();
    properties.values = Some(cloned_values(&sent).ok_or(())?);
    let text = |key: &str| {
        let (_, _, value) = found.iter().find(|(name, ..)| name == key)?;
        diagnostic_string(value.as_ref()?.get_nanbox_f64())
    };
    let message = text("message");
    let stack = text("stack");
    let mut index = 0;
    for (name, flags, value) in found {
        let position = value.map(|_| {
            index += 1;
            index - 1
        });
        properties.attrs.push((name, flags, position));
    }
    if !code_seen {
        // Native diagnostics can expose code through named access without a
        // reflected own key. Scripted code getters were already visited.
        let key = scope.root_raw_mut_ptr(js_string_from_bytes(b"code".as_ptr(), 4));
        let code = perry_runtime::exception::catch_js_throw(|| {
            perry_runtime::object::js_object_get_field_by_name_f64(
                perry_runtime::value::js_nanbox_get_pointer(thrown.get_nanbox_f64()) as *const _,
                key.get_raw_const_ptr(),
            )
        })
        .unwrap_or_else(|_| js_undefined());
        if !is_undefined(code) {
            properties.code = cloned_diagnostic(code);
        }
    }
    Ok(WorkerErrorMessage {
        value: SerializedValue::Error {
            name: family.to_vec(),
            message,
            stack,
            cause,
        },
        properties,
    })
}
