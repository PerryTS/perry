pub const UNDEF: u8 = 0;
pub const NOT_UNDEF: u8 = 1;
pub const NULLISH: u8 = 2;
pub const NOT_NULLISH: u8 = 3;
pub const TRUTHY: u8 = 4;
pub const FALSY: u8 = 5;
/// A value that is no String after ToPrimitive: an operand of `+` that
/// lets the other operand's numeric kinds reach the result.
pub const NOT_STR: u8 = 6;
/// A primitive a sloppy function's `this` boxes (ECMA-262 10.2.1.2
/// step 6, ToObject 7.1.18), one test per wrapper kind: a Number, a
/// String, a Boolean, a BigInt or Symbol.
pub const BOXED_NUM: u8 = 7;
pub const BOXED_STR: u8 = 8;
pub const BOXED_BOOL: u8 = 9;
pub const BOXED_OTHER: u8 = 10;
/// A value no call can take (IsCallable false, ECMA-262 7.2.3): every
/// primitive, and an object token that is surely no function
/// (`builtins::methods::surely_callable`); the `then` read of a value
/// a promise resolves with (`Cons::Fulfil`).
pub const NOT_CALLABLE: u8 = 11;
/// The value of `ArrayBuffer` (`SharedArrayBuffer`) where a failed
/// `instanceof` of the name narrows (`Cons::NotBuffer`): any value but
/// the intrinsic constructor (a program store, ⊤) lets every value of
/// the left-hand side through; a primitive throws and lets none.
pub const NOT_BUFFER_CTOR: u8 = 12;
pub const NOT_SHARED_BUFFER_CTOR: u8 = 13;
/// `=== false` true (`IS_FALSE`) or false (`NOT_FALSE`), and the same
/// for `true`: no object is a Boolean, so only `NOT_*` admits one.
pub const IS_FALSE: u8 = 14;
pub const NOT_FALSE: u8 = 15;
pub const IS_TRUE: u8 = 16;
pub const NOT_TRUE: u8 = 17;
/// Rule G3: `=== lit` true for a String (Number, `null`) literal: only a
/// value of that type can be (ECMA-262 7.2.16 step 1); `=== undefined`
/// is `UNDEF`. No object is one.
pub const IS_STR: u8 = 18;
pub const IS_NUM: u8 = 19;
pub const IS_NULL: u8 = 20;
/// Rule T2: `x.key !== null` true (`=== null` false): every value but
/// `null` is not strictly equal to `null` (ECMA-262 7.2.16 step 1, the
/// Null type has one value); `undefined` and every object pass.
pub const NOT_NULL: u8 = 21;
/// Rule T7: the value of `Object` where `x !== Object.prototype` narrows
/// (`Cons::NotObjectProto`): any value but the intrinsic constructor (a
/// program store, ⊤, a primitive) lets every value of `x` through.
pub const NOT_OBJECT_CTOR: u8 = 22;
/// A value that is no Object (ECMA-262 10.2.2 [[Construct]] step 10):
/// a constructor body result that makes a base `new` yield its `this`.
/// Every primitive; no object or function token.
pub const NOT_OBJECT: u8 = 23;
/// Rule NOT-ERROR: the value of `Error` where a failed `x instanceof
/// Error` narrows (`Cons::NotInstance`): any value but the intrinsic
/// constructor (a program store, ⊤) lets every value of `x` through; a
/// primitive throws and lets none.
pub const NOT_ERROR_CTOR: u8 = 24;
/// Rule NOT-INSTANCE: the value of `Array` (`Date`) where a failed
/// `x instanceof Array` (`Date`) narrows (`Cons::NotInstance`), as
/// `NOT_ERROR_CTOR`.
pub const NOT_ARRAY_CTOR: u8 = 25;
pub const NOT_DATE_CTOR: u8 = 26;
/// `typeof x === "symbol"` true (`IS_SYMBOL`) or false (`NOT_SYMBOL`):
/// `typeof` gives "symbol" exactly for a Symbol (ECMA-262 13.5.3
/// table). No object is one, so only `NOT_SYMBOL` admits one.
pub const IS_SYMBOL: u8 = 27;
pub const NOT_SYMBOL: u8 = 28;
/// Rule R-DEAD-REGION (A): `typeof x === "object"` true (`TYPEOF_OBJ`) or
/// false (`NOT_TYPEOF_OBJ`), and the same for "function" (`TYPEOF_FN`,
/// `NOT_TYPEOF_FN`). ECMA-262 13.5.3 table: "object" for `null` and an
/// object without [[Call]], "function" for an object with [[Call]]; every
/// other primitive gives its own name. The primitive kinds are exact. An
/// object token admits a side unless it surely is on the other one
/// (`solve/apply/filters/narrow.rs`): a function (`typeof_function_tok`)
/// never gives "object", an object `never_callable` never gives
/// "function"; a Proxy admits both (its [[Call]] is found during the solve).
pub const TYPEOF_OBJ: u8 = 29;
pub const NOT_TYPEOF_OBJ: u8 = 30;
pub const TYPEOF_FN: u8 = 31;
pub const NOT_TYPEOF_FN: u8 = 32;
/// R-ITER-SELF (`Cons::IterSelf`): an `@@iterator` read with which the
/// runtime's GetIterator returns the value itself (`undefined`) or throws
/// (any other primitive, a non-function object): every primitive, and any
/// object but a program function, a native function or a bound function
/// (a class ref is called through no closure pointer: it is kept too).
pub const ITER_SELF: u8 = 33;
/// Rule PX-KEY-NUM: a primitive key value whose ToPropertyKey (ECMA-262
/// 7.1.19) is neither the value itself (a String, a Symbol) nor a Number's
/// text: `undefined`, `null`, a Boolean, a BigInt. ToPrimitive (7.1.1)
/// returns a primitive as it is, so the key is its ToString (7.1.17):
/// always a String, never a Symbol. No object token admits it.
pub const KEY_COERCED: u8 = 34;
/// Rule PX-KEY-NUM: an object key value. ToPropertyKey (7.1.19) runs its
/// ToPrimitive (7.1.1), whose code returns any primitive: the key is some
/// String or Symbol. Every object token admits it, no primitive.
pub const KEY_OBJECT: u8 = 35;
/// Rule R-PX-ARM: a trap read (GetMethod( handler, name ), ECMA-262 7.3.11)
/// with which the Proxy's internal method takes the forward arm (10.5.x:
/// "If trap is undefined, return ? target.[[...]]"): `undefined` (a missed
/// read too) and `null`, and a value the runtime calls no closure for: any
/// other primitive, and any object but a program function, a native
/// function or a bound function (the token test of `ITER_SELF`).
pub const PX_FORWARD: u8 = 36;

/// What admitted a test: a primitive kind of the node, or a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    Prim,
    Tok(u32),
}

/// Negative controls of rule GUARD-ONCE (`FactsConfig::sabotage`,
/// `tests::guard_once`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuardOnceSabotage {
    #[default]
    None,
    /// `guardonce-test`: a pop takes the verdict of the first test it
    /// decides for every other test of the node.
    Test,
    /// `guardonce-marker`: a delta that holds a marker is shared too.
    Marker,
    /// `guardonce-attach-fired`: a guard whose edge the attach replay made
    /// inside a clause counts as fired.
    AttachFired,
    /// `guardsplit-drop`: a split delta loses its values that are not plain.
    SplitDrop,
    /// `guardsplit-plain`: a split delta takes every value for a plain one.
    SplitPlain,
    /// `guardattach-stale`: a verdict that nothing admits is kept when the
    /// node's set has grown.
    AttachStale,
}

/// The primitive kinds (`prim` bits) a test admits.
pub fn prims(test: u8) -> u16 {
    use super::prim as p;
    match test {
        UNDEF => p::UNDEF,
        NOT_UNDEF => p::ALL & !p::UNDEF,
        NULLISH => p::UNDEF | p::NULL,
        NOT_NULLISH => p::ALL & !(p::UNDEF | p::NULL),
        // Every primitive kind but `undefined`/`null` has a truthy value.
        TRUTHY => p::NUM | p::STR | p::TRUE | p::BIGINT | p::SYMBOL,
        NOT_STR => p::ALL & !p::STR,
        BOXED_NUM => p::NUM,
        BOXED_STR => p::STR,
        BOXED_BOOL => p::BOOL,
        BOXED_OTHER => p::BIGINT | p::SYMBOL,
        NOT_CALLABLE => p::ALL,
        // A primitive right-hand side throws (InstanceofOperator step
        // 1): it selects no false side.
        NOT_BUFFER_CTOR
        | NOT_SHARED_BUFFER_CTOR
        | NOT_ERROR_CTOR
        | NOT_ARRAY_CTOR
        | NOT_DATE_CTOR => 0,
        // ECMA-262 7.2.16 IsStrictlyEqual with a Boolean constant: only
        // that Boolean is (`IS_*`); every other value is not (`NOT_*`).
        IS_FALSE => p::FALSE,
        NOT_FALSE => p::ALL & !p::FALSE,
        IS_TRUE => p::TRUE,
        NOT_TRUE => p::ALL & !p::TRUE,
        IS_STR => p::STR,
        IS_NUM => p::NUM,
        IS_NULL => p::NULL,
        NOT_NULL => p::ALL & !p::NULL,
        NOT_OBJECT_CTOR => p::ALL,
        NOT_OBJECT => p::ALL,
        IS_SYMBOL => p::SYMBOL,
        NOT_SYMBOL => p::ALL & !p::SYMBOL,
        TYPEOF_OBJ => p::NULL,
        NOT_TYPEOF_OBJ => p::ALL & !p::NULL,
        TYPEOF_FN => 0,
        NOT_TYPEOF_FN => p::ALL,
        ITER_SELF | PX_FORWARD => p::ALL,
        KEY_COERCED => p::UNDEF | p::NULL | p::BOOL | p::BIGINT,
        KEY_OBJECT => 0,
        // `0`, `""`, `false`, `0n`, `null`, `undefined`.
        _ => p::NUM | p::STR | p::FALSE | p::BIGINT | p::NULL | p::UNDEF,
    }
}

/// An object or function token admits the test.
pub fn objects(test: u8) -> bool {
    matches!(
        test,
        NOT_UNDEF
            | NOT_NULLISH
            | TRUTHY
            | NOT_STR
            | NOT_FALSE
            | NOT_TRUE
            | NOT_NULL
            | NOT_SYMBOL
            | KEY_OBJECT
    )
}
