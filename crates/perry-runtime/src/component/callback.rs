use super::*;
use crate::gc::RuntimeHandle;
use std::cell::Cell;

mod batch;
pub(super) mod saved;
#[cfg(test)]
mod saved_tests;
pub(super) use batch::{FrameBatch, InvocationFrame};

pub(super) enum FrameValue<'a> {
    Root(RuntimeHandle<'a>),
    Row(batch::RowSlot<'a>),
}
impl FrameValue<'_> {
    pub fn get_nanbox_f64(&self) -> f64 {
        match self {
            Self::Root(root) => root.get_nanbox_f64(),
            Self::Row(slot) => slot.get_nanbox_f64(),
        }
    }
    pub fn set_nanbox_f64(&self, value: f64) {
        match self {
            Self::Root(root) => root.set_nanbox_f64(value),
            Self::Row(slot) => slot.set_nanbox_f64(value),
        }
    }
}

impl crate::exception::throw_leaf::CaughtSlot for FrameValue<'_> {
    fn get(&self) -> f64 {
        self.get_nanbox_f64()
    }
    fn put(&self, value: f64) {
        self.set_nanbox_f64(value);
    }
}

enum ErrorSlot<'a> {
    Vacant(FrameValue<'a>),
    Caught(crate::exception::throw_leaf::StoredCaught<FrameValue<'a>>),
}

pub(super) struct FrameError<'a>(Cell<Option<ErrorSlot<'a>>>);
impl<'a> FrameError<'a> {
    // Slot reads and writes cannot allocate or reenter, so taking the carrier
    // briefly never exposes an empty slot to a program callback or GC.
    fn with_slot<T>(&self, read: impl FnOnce(&ErrorSlot<'a>) -> T) -> T {
        let slot = self.0.take().unwrap();
        let value = read(&slot);
        self.0.set(Some(slot));
        value
    }

    pub fn new(slot: FrameValue<'a>) -> Self {
        Self(Cell::new(Some(ErrorSlot::Vacant(slot))))
    }
    pub fn is_caught(&self) -> bool {
        self.with_slot(|slot| matches!(slot, ErrorSlot::Caught(_)))
    }
    pub fn get_nanbox_f64(&self) -> f64 {
        self.with_slot(|slot| match slot {
            ErrorSlot::Vacant(slot) => slot.get_nanbox_f64(),
            ErrorSlot::Caught(error) => error.value(),
        })
    }
    fn capture(&self, error: crate::exception::Caught) {
        let previous = self.0.take().unwrap();
        let next = match previous {
            ErrorSlot::Vacant(slot) => ErrorSlot::Caught(error.store(slot)),
            caught @ ErrorSlot::Caught(_) => caught,
        };
        self.0.set(Some(next));
    }
    fn caught(&self) -> Option<crate::exception::Caught> {
        self.with_slot(|slot| match slot {
            ErrorSlot::Vacant(_) => None,
            ErrorSlot::Caught(error) => Some(error.caught()),
        })
    }
}

pub(super) struct Frame<'a> {
    pub owner: FrameValue<'a>,
    pub error: FrameError<'a>,
}

impl<'a> Frame<'a> {
    pub fn new(scope: &'a RuntimeHandleScope, owner: f64) -> Self {
        Self {
            owner: FrameValue::Root(scope.root_nanbox_f64(owner)),
            error: FrameError::new(FrameValue::Root(scope.root_nanbox_f64(undefined()))),
        }
    }
    pub fn token(&self) -> u64 {
        self as *const Self as usize as u64
    }
    pub fn capture(&self, error: crate::exception::Caught) {
        self.error.capture(error);
    }
    pub fn rethrow(&self) {
        if let Some(error) = self.error.caught() {
            crate::exception::rethrow_caught(error);
        }
    }
}

pub(super) fn reply(output: *mut Buffer, value: Vec<u8>) {
    let value = value.into_boxed_slice();
    unsafe {
        *output = Buffer {
            len: value.len(),
            data: Box::into_raw(value).cast(),
        };
    }
}

pub(super) unsafe extern "C" fn free(buffer: Buffer) {
    if !buffer.data.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            buffer.data,
            buffer.len,
        )));
    }
}

pub(super) unsafe extern "C" fn invoke(
    token: u64,
    interface: *const u8,
    interface_len: usize,
    function: *const u8,
    function_len: usize,
    args: *const u8,
    args_len: usize,
    output: *mut Buffer,
) -> i32 {
    invoke_for(
        &*(token as usize as *const Frame<'_>),
        None,
        ImportCall {
            interface,
            interface_len,
            function,
            function_len,
            args,
            args_len,
        },
        output,
    )
}

/// The import a component calls, and its arguments.
pub(super) struct ImportCall {
    pub(super) interface: *const u8,
    pub(super) interface_len: usize,
    pub(super) function: *const u8,
    pub(super) function_len: usize,
    pub(super) args: *const u8,
    pub(super) args_len: usize,
}

pub(super) unsafe fn invoke_for(
    frame: &Frame<'_>,
    origin: Option<u64>,
    ImportCall {
        interface,
        interface_len,
        function,
        function_len,
        args,
        args_len,
    }: ImportCall,
    output: *mut Buffer,
) -> i32 {
    let scope = RuntimeHandleScope::new();
    let lifetime = scope.root_nanbox_f64(undefined());
    let mut parsed_args: Vec<Value> = Vec::new();
    let mut pending = false;
    let mut input = Value::Null;
    let mut request = None;
    let mut roots = crate::gc::RootedSlice::new();
    let mut values = Vec::new();
    let outcome = crate::exception::catch_thrown(|| {
        let interface = std::str::from_utf8(std::slice::from_raw_parts(interface, interface_len))
            .unwrap_or_else(|_| fail("Invalid component interface name"));
        let function = std::str::from_utf8(std::slice::from_raw_parts(function, function_len))
            .unwrap_or_else(|_| fail("Invalid component function name"));
        input = serde_json::from_slice(std::slice::from_raw_parts(args, args_len))
            .unwrap_or_else(|_| fail("Invalid component callback arguments"));
        request = input["$asyncRequest"].as_str().map(str::to_owned);
        parsed_args = (if request.is_some() {
            &input["args"]
        } else {
            &input
        })
        .as_array()
        .unwrap_or_else(|| fail("Invalid component callback arguments"))
        .clone();
        let imports = scope.root_nanbox_f64(context::imports(frame.owner.get_nanbox_f64()));
        let namespace = scope.root_nanbox_f64(if interface.is_empty() {
            imports.get_nanbox_f64()
        } else {
            field(imports.get_nanbox_f64(), interface.as_bytes())
        });
        let callback =
            scope.root_nanbox_f64(field(namespace.get_nanbox_f64(), function.as_bytes()));
        let context = context::get(frame.owner.get_nanbox_f64());
        let world = &(*context).world;
        let signature = context::signature(world, "imports", interface, function);
        if (signature["async"] == true) != request.is_some() {
            fail("Component import calling convention mismatch");
        }
        let params = signature["params"].as_array().unwrap();
        if params.len() != parsed_args.len() {
            fail("Component callback argument count mismatch");
        }
        lifetime.set_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::array::js_array_alloc_with_length(1) as i64,
        ));
        crate::array::js_array_set_f64(array_pointer(lifetime.get_nanbox_f64()).unwrap(), 0, 1.0);
        for (arg, param) in parsed_args.iter().zip(params) {
            roots.push(scope.root_nanbox_f64(value::decode_with_lifetime(
                arg,
                &param["ty"],
                world,
                frame.owner.get_nanbox_f64(),
                lifetime.get_nanbox_f64(),
            )));
        }
        values.extend(roots.iter().map(|root| root.get_nanbox_f64()));
        let result = scope.root_nanbox_f64(crate::closure::js_native_call_value(
            callback.get_nanbox_f64(),
            crate::closure::plain_call_receiver(),
            values.as_ptr(),
            values.len(),
        ));
        if let Some(request) = request.as_deref() {
            if let Some(origin) = origin {
                super::persistent::imports::register(
                    frame.owner.get_nanbox_f64(),
                    origin,
                    request,
                    result.get_nanbox_f64(),
                    lifetime.get_nanbox_f64(),
                    &signature["result"],
                );
            } else {
                super::asynchronous::imports::register(
                    frame.owner.get_nanbox_f64(),
                    request,
                    result.get_nanbox_f64(),
                    lifetime.get_nanbox_f64(),
                    &signature["result"],
                );
            }
            pending = true;
            Vec::new()
        } else {
            let retained = scope.root_nanbox_f64(if let Some(origin) = origin {
                super::persistent::imports::new_response_plan(frame.owner.get_nanbox_f64(), origin)
            } else {
                value::retention::new_plan()
            });
            serde_json::to_vec(&value::typed::result(
                result.get_nanbox_f64(),
                &signature["result"],
                world,
                frame.owner.get_nanbox_f64(),
                retained.get_nanbox_f64(),
            ))
            .expect("component value is JSON")
        }
    });
    if !pending && let Some(array) = array_pointer(lifetime.get_nanbox_f64()) {
        crate::array::js_array_set_f64(array, 0, 0.0);
    }
    drop((input, request));
    match outcome {
        Ok(bytes) => {
            reply(output, bytes);
            if pending {
                perry_abi::component_host::ASYNC_PENDING
            } else {
                perry_abi::component_host::OK
            }
        }
        Err(error) => {
            frame.capture(error);
            reply(output, b"JavaScript component import threw".to_vec());
            perry_abi::component_host::ERROR
        }
    }
}

/// Resource events use the live embedding frame without reentering its Store.
pub(super) unsafe extern "C" fn resource_invoke(
    token: u64,
    event: *const u8,
    event_len: usize,
    output: *mut Buffer,
) -> i32 {
    resource_for(
        &*(token as usize as *const Frame<'_>),
        None,
        event,
        event_len,
        output,
    )
}
pub(super) unsafe fn resource_for(
    frame: &Frame<'_>,
    origin: Option<u64>,
    event: *const u8,
    event_len: usize,
    output: *mut Buffer,
) -> i32 {
    let mut prepared = Vec::new();
    let mut parsed = Value::Null;
    let outcome = crate::exception::catch_thrown(|| {
        parsed = serde_json::from_slice(std::slice::from_raw_parts(event, event_len))
            .unwrap_or_else(|_| fail("Invalid component resource event"));
        if parsed["kind"] == "drain" {
            let context = context::get(frame.owner.get_nanbox_f64());
            serde_json::to_vec(&std::mem::take(&mut (*context).pending_resource_drops)).unwrap()
        } else {
            if let Some(origin) = origin {
                prepared = super::persistent::imports::prepare_commits(
                    frame.owner.get_nanbox_f64(),
                    origin,
                    &parsed,
                );
            }
            super::host_resource::payload::event(frame.owner.get_nanbox_f64(), &parsed);
            if let Some(origin) = origin {
                super::persistent::imports::release_commits(
                    frame.owner.get_nanbox_f64(),
                    origin,
                    &prepared,
                );
            }
            b"[]".to_vec()
        }
    });
    drop((parsed, prepared));
    match outcome {
        Ok(bytes) => {
            reply(output, bytes);
            perry_abi::component_host::OK
        }
        Err(error) => {
            frame.capture(error);
            reply(output, b"JavaScript host resource event threw".to_vec());
            perry_abi::component_host::ERROR
        }
    }
}
