// Proven private accesses of a class evaluated more than once.
//
// Such a class has one private namespace per evaluation, so the ShapeId of
// the receiver does not decide an access alone: the access also resolves
// `#x` to an evaluation, from the lexical brand of the running member or from
// its brand owner (`private_access_owner`). `PrivateEnvironment` is that
// second input as scalars, and an element is present, at one slot, as a
// function of (environment, ShapeId, class, name). A receiver of another
// evaluation carries other element names, hence another ShapeId, and an
// access from another evaluation has another environment: both miss, and the
// general path answers or throws.

/// What an access resolves its private names with, without a managed address:
/// identity serials are assigned once and ShapeIds are never reused.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PrivateEnvironment {
    /// The serial of the class object on top of the lexical brand stack; 0
    /// when the top names no evaluation. With `LEXICAL_DIRECT`, the top is of
    /// another receiver than the brand owner.
    lexical: u64,
    /// The brand owner: `OWNER_CLASS | serial` of a class object,
    /// `OWNER_BRAND | serial` of the evaluation an instance's metadata names,
    /// the instance's ShapeId (which names its evaluation) without one, or 0
    /// for a value that is no object.
    owner: u64,
}

const OWNER_CLASS: u64 = 1 << 63;
const OWNER_BRAND: u64 = 1 << 62;
const LEXICAL_DIRECT: u64 = 1 << 63;

/// The identity serial of the class object `bits` names.
#[inline(always)]
unsafe fn class_object_serial(bits: u64) -> Option<u64> {
    let (object, _) = private_plain_receiver_shape(f64::from_bits(bits))?;
    // A1_UNPROVEN: record-first: class object from the brand stack (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(object as *mut _));
    if meta.is_null() {
        return None;
    }
    let serial = (*meta).proto_serial;
    (serial != 0 && serial < OWNER_BRAND).then_some(serial)
}

impl PrivateEnvironment {
    /// The environment of an access whose brand owner is `brand_owner`, or
    /// `None` when an input has no scalar identity. `receiver` is the
    /// receiver's [`private_plain_receiver_shape`]. GC leaf.
    #[inline(always)]
    unsafe fn of(
        brand_owner: f64,
        obj: f64,
        receiver: (*const ObjectHeader, LayoutWord),
    ) -> Option<Self> {
        // A frame with several entries resolves `#x` by its class as well.
        let top = sole_lexical_brand();
        let lexical = match top? {
            Some([brand, receiver, _]) if JSValue::from_bits(brand).is_pointer() => {
                let direct = receiver != 0 && receiver != brand_owner.to_bits();
                class_object_serial(brand)? | if direct { LEXICAL_DIRECT } else { 0 }
            }
            _ => 0,
        };
        if !JSValue::from_bits(brand_owner.to_bits()).is_pointer() {
            return Some(Self { lexical, owner: 0 });
        }
        let (object, shape) = if brand_owner.to_bits() == obj.to_bits() {
            receiver
        } else {
            private_plain_receiver_shape(brand_owner)?
        };
        let owner = if crate::codegen_abi::is_ordinary_record_word(
            crate::object::layout_desc::layout_id_of_word(shape.0),
        ) {
            // A1_UNPROVEN: record-first: ordinary by its layout word (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(object as *mut _));
            if !meta.is_null() && (*meta).private_evaluation_brand != 0 {
                OWNER_BRAND | class_object_serial((*meta).private_evaluation_brand)?
            } else {
                u64::from(shape.0)
            }
        } else {
            let owner = super::super::static_private_owner_current().unwrap_or(brand_owner);
            OWNER_CLASS | class_object_serial(owner.to_bits())?
        };
        Some(Self { lexical, owner })
    }
}

/// One learned element: in `environment`, a receiver of `shape_id` carries
/// the private field `name` in slot `slot`, or (`slot` = `NO_ELEMENT_SLOT`)
/// the class brand, which covers every private method and accessor.
#[derive(Clone, Copy)]
struct EvaluatedPrivateProof {
    environment: PrivateEnvironment,
    shape_id: LayoutWord,
    class_id: u32,
    /// The caller's name address; a hit also compares the bytes.
    site_name: usize,
    name: &'static str,
    slot: u32,
}

impl EvaluatedPrivateProof {
    const EMPTY: Self = Self {
        environment: PrivateEnvironment {
            lexical: 0,
            owner: 0,
        },
        shape_id: LayoutWord(0),
        class_id: 0,
        site_name: 0,
        name: "",
        slot: NO_ELEMENT_SLOT,
    };
}

const EVALUATED_PROOF_SETS: usize = 128;

crate::perry_thread_local! {
    /// Scalars only, so not a GC root; an evicted entry costs one general
    /// access.
    static EVALUATED_PROOF_CACHE: [[std::cell::Cell<EvaluatedPrivateProof>; 2]; EVALUATED_PROOF_SETS] =
        const {
            [const { [const { std::cell::Cell::new(EvaluatedPrivateProof::EMPTY) }; 2] };
                EVALUATED_PROOF_SETS]
        };
}

#[inline(always)]
fn evaluated_proof_set(environment: PrivateEnvironment, shape: LayoutWord, name: usize) -> usize {
    let key = (environment.lexical ^ environment.owner.rotate_left(32) ^ u64::from(shape.0))
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (name as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    (key >> 57) as usize & (EVALUATED_PROOF_SETS - 1)
}

/// The receiver and the field's slot (`NO_ELEMENT_SLOT` for the brand) when a
/// learned proof covers this access. GC leaf; `None` proves nothing.
#[inline]
unsafe fn evaluated_private_hit(
    obj: f64,
    brand_owner: f64,
    class_id: u32,
    name: &[u8],
    is_field: bool,
) -> Option<(*mut ObjectHeader, u32)> {
    if !private_template_may_be_evaluated(class_id) {
        return None;
    }
    let (object, shape_id) = private_plain_receiver_shape(obj)?;
    let environment = PrivateEnvironment::of(brand_owner, obj, (object, shape_id))?;
    let set = evaluated_proof_set(environment, shape_id, name.as_ptr() as usize);
    let matches = |proof: &EvaluatedPrivateProof| {
        proof.shape_id == shape_id
            && proof.environment == environment
            && proof.class_id == class_id
            && proof.site_name == name.as_ptr() as usize
            && (proof.slot != NO_ELEMENT_SLOT) == is_field
            && proof.name.as_bytes() == name
    };
    let proof = EVALUATED_PROOF_CACHE.with(|cache| {
        let [first, second] = &cache[set];
        Some(first.get())
            .filter(matches)
            .or_else(|| Some(second.get()).filter(matches))
    })?;
    Some((object as *mut ObjectHeader, proof.slot))
}

/// The value of private field `name` when a learned proof covers the read.
#[inline]
unsafe fn evaluated_private_field_get(
    obj: f64,
    brand_owner: f64,
    class_id: u32,
    name: &[u8],
) -> Option<f64> {
    let (object, slot) = evaluated_private_hit(obj, brand_owner, class_id, name, true)?;
    let bits = *private_slot_address(object, slot);
    // An optional element is absent until its definition fills the slot.
    (bits != crate::value::TAG_HOLE).then(|| f64::from_bits(bits))
}

/// Store `value` into private field `name` when a learned proof covers the
/// write. The slot store keeps the field's lane and runs the write barrier.
#[inline]
unsafe fn evaluated_private_field_set(
    obj: f64,
    brand_owner: f64,
    class_id: u32,
    name: &[u8],
    value: f64,
) -> bool {
    let Some((object, slot)) = evaluated_private_hit(obj, brand_owner, class_id, name, true) else {
        return false;
    };
    *private_slot_address(object, slot) != crate::value::TAG_HOLE
        && PrivatePlace::Slot {
            slot,
            live: slot + 1,
        }
        .store_on(object, value)
}

#[inline(always)]
unsafe fn private_slot_address(object: *mut ObjectHeader, slot: u32) -> *const u64 {
    (object as *const u8).add(crate::object::header::meta_form_slot_off(slot) as usize)
        as *const u64
}

/// Remember an access the general path has just allowed. Reads the same
/// inputs it resolved the evaluation from; allocates nothing.
#[cold]
#[inline(never)]
unsafe fn evaluated_private_learn(
    obj: f64,
    brand_owner: f64,
    class_id: u32,
    name: &[u8],
    is_field: bool,
) {
    if !private_template_may_be_evaluated(class_id) {
        return;
    }
    let Some((object, shape_id)) = private_plain_receiver_shape(obj) else {
        return;
    };
    let (Some(environment), Some(interned)) = (
        PrivateEnvironment::of(brand_owner, obj, (object, shape_id)),
        intern_private_name(name),
    ) else {
        return;
    };
    // A ShapeId names an evaluation for an instance only: two class objects may
    // share one.
    if environment.owner != 0
        && environment.owner & (OWNER_CLASS | OWNER_BRAND) == 0
        && super::super::class_registry::is_class_object_value(brand_owner)
    {
        return;
    }
    let evaluation_id = match private_access_owner(brand_owner, class_id) {
        Some(owner) if super::super::class_ref_id(f64::from_bits(owner)).is_some() => {
            PRIVATE_TEMPLATE_EVALUATION_ID
        }
        Some(owner) => {
            // Only the declaring class's own object is a function of its
            // serial; a derived class's answer also reads its brand.
            if (environment.lexical == 0 || environment.lexical & LEXICAL_DIRECT != 0)
                && environment.owner & OWNER_CLASS != 0
                && crate::object::object_member_class_id(
                    JSValue::from_bits(owner).as_pointer::<ObjectHeader>(),
                ) != class_id
            {
                return;
            }
            let class = JSValue::from_bits(owner).as_pointer::<ObjectHeader>();
            // A1_UNPROVEN: record-first: class object of the evaluation (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(class as *mut _));
            if meta.is_null() || (*meta).native_state == 0 {
                return;
            }
            (*meta).native_state
        }
        // Without an owner the receiver's own evaluation decides, which the
        // environment covers only when the receiver is the owner.
        None if obj.to_bits() == brand_owner.to_bits() => PRIVATE_TEMPLATE_EVALUATION_ID,
        None => return,
    };
    let slot = if is_field {
        let word = private_field_site_word(object, shape_id, class_id, evaluation_id, interned);
        if word == 0 {
            return;
        }
        let off = (word >> 32) & PRIVATE_FIELD_SITE_SLOT_MASK;
        (off as u32 - crate::object::header::meta_form_slot_off(0)) / 8
    } else {
        if !crate::object::shapes::object_has_brand(
            object,
            private_brand_id(class_id, evaluation_id),
        ) {
            return;
        }
        NO_ELEMENT_SLOT
    };
    let set = evaluated_proof_set(environment, shape_id, name.as_ptr() as usize);
    let learned = EvaluatedPrivateProof {
        environment,
        shape_id,
        class_id,
        site_name: name.as_ptr() as usize,
        name: interned,
        slot,
    };
    EVALUATED_PROOF_CACHE.with(|cache| {
        let [first, second] = &cache[set];
        second.set(first.get());
        first.set(learned);
    });
}
