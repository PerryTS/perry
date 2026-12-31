//! Default-derived Construct uses the original argument list. Its own-field
//! entry and constructor kind are immutable ClassDeclaration image facts.
use super::class_registry::declarations::{CLASS_DECL_DEFAULT_DERIVED, class_declaration};
use perry_abi::layouts::CLASS_DECL_ONLY_SUPER;

/// The classes [`promise_chain`] looks at: a bound on its walk. A deeper
/// chain only loses the fast path.
const MAX_PROMISE_CHAIN: usize = 32;

/// %Promise%, when `ctor` is a class whose superclasses end there and `accepts`
/// says yes to each class function and its id. Every step is the
/// [[Prototype]] a class has now, as `super()` reads it, so
/// `Object.setPrototypeOf` on a class is seen here.
fn promise_chain(ctor: f64, accepts: impl Fn(usize, u32) -> bool) -> Option<usize> {
    let promise = crate::array::intrinsic_constructor_addr_if_bound(
        super::BuiltinConstructorIdentity::Promise,
    );
    let mut bits = ctor.to_bits();
    for _ in 0..=MAX_PROMISE_CHAIN {
        if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG
            || !crate::closure::is_closure_bits(bits)
        {
            return None;
        }
        let ptr = (bits & crate::value::POINTER_MASK) as usize;
        if ptr == promise {
            return Some(ptr);
        }
        let closure = ptr as *mut crate::closure::ClosureHeader;
        // SAFETY: a live closure cell, proven above.
        unsafe {
            let class_id = super::class_value::class_closure_id_unchecked(closure)?;
            if !accepts(ptr, class_id) {
                return None;
            }
            bits = super::class_value::constructor_parent_bits(closure);
        }
    }
    None
}

/// Whether `new ctor(executor)` only runs %Promise% and gives the result the
/// prototype of `ctor`: a chain of classes with nothing of their own to
/// construct (an image fact of each declaration) that ends at the intrinsic.
pub(crate) fn constructs_only_promise(ctor: f64) -> bool {
    promise_chain(ctor, |_, class_id| {
        class_declaration(class_id)
            .is_some_and(|declaration| declaration.flags & CLASS_DECL_ONLY_SUPER != 0)
    })
    .is_some()
}

/// Whether `ctor[@@species]` is `ctor`, answered by the getter %Promise% was
/// born with: no class of the chain owns the key and %Promise% still has its
/// own. No code of the program runs to ask.
pub(crate) fn has_promise_species(ctor: f64) -> bool {
    use super::shaped_symbols::Species;
    use crate::closure::props::fn_species;
    // SAFETY: `promise_chain` hands out live closure cells.
    promise_chain(
        ctor,
        |class, _| unsafe { fn_species(class) } == Species::Absent,
    )
    .is_some_and(|promise| unsafe { fn_species(promise) } == Species::Intrinsic)
}

pub(crate) unsafe fn try_construct(
    class_id: u32,
    owner: Option<f64>,
    this: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let declaration = class_declaration(class_id)?;
    if declaration.flags & CLASS_DECL_DEFAULT_DERIVED == 0 {
        return None;
    }
    let initializer = declaration.default_derived_initializer;
    debug_assert!(!initializer.is_null());
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this);
    let owner = owner.map(|value| scope.root_nanbox_f64(value));
    let args = if args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let args = scope.root_nanbox_f64_slice(args);
    let owner = match owner {
        Some(owner) => owner.get_nanbox_f64(),
        None => {
            let class = super::class_value::class_value(class_id);
            if constructs_only_promise(class) {
                let executor = args.first().map(|h| h.get_nanbox_f64());
                let executor = executor.unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
                return Some(crate::promise::subclass::js_promise_subclass_init(
                    receiver.get_nanbox_f64(),
                    executor,
                ));
            }
            class
        }
    };
    let owner = scope.root_nanbox_f64(owner);
    let _evaluation = super::class_registry::push_active_class_evaluation(owner.get_nanbox_f64());
    let parent = scope.root_nanbox_f64(super::js_object_get_prototype_of(owner.get_nanbox_f64()));
    let _new_target = super::SuperNewTargetScope::bind(&scope, receiver.get_nanbox_f64());
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    let result = super::class_registry::js_class_value_super_construct_site(
        parent.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
        std::ptr::null(),
    );
    let result =
        super::class_registry::js_ctor_return_override(receiver.get_nanbox_f64(), result, 0);
    receiver.set_nanbox_f64(result);
    // The entry takes the already bound derived this. It neither forwards a
    // fixed parameter band nor replays any superclass field initializer.
    let initialize = crate::closure::body_call::js_bare_body_fn_unwind!(initializer; a0);
    super::private_lexical_brand_push_for(
        crate::exception::frame_mark(),
        owner.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    );
    initialize(receiver.get_nanbox_f64());
    super::private_lexical_brand_pop();
    Some(receiver.get_nanbox_f64())
}
