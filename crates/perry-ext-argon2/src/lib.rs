//! Native bindings for the npm `argon2` package: `hash`, `verify` and
//! `needsRehash` with the options, defaults, limits and messages of the
//! original. The derivation runs on the shared blocking pool; JavaScript
//! values are read and built only on the thread that owns the heap.
//!
//! The bundled stdlib build re-exports this crate, so both link modes share
//! one provider per symbol.
#![deny(unsafe_op_in_unsafe_fn)]

mod digest;

use argon2::{Algorithm, Argon2, AssociatedData, ParamsBuilder, Version};
use digest::Digest;
use perry_ffi::{
    ErrorKind, JsPromise, JsValue, Promise, TransientRootScope, bytes, error_value_with_code,
    object_field_by_name, pool, throw_with_code,
};

/// What a call throws, or rejects with.
struct Fault {
    kind: ErrorKind,
    code: &'static str,
    message: String,
}

impl Fault {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: "",
            message: message.into(),
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Error, message)
    }

    fn type_error(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::TypeError, message)
    }

    fn range(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::RangeError, message)
    }

    fn reject(self, promise: JsPromise) {
        promise.reject_with(move || error_value_with_code(&self.message, self.code, self.kind));
    }
}

fn read_bytes(value: JsValue) -> Option<Vec<u8>> {
    bytes::no_gc(|scope| bytes::borrow(value, scope).map(<[u8]>::to_vec))
}

fn read_password(value: JsValue) -> Result<Vec<u8>, Fault> {
    value
        .to_owned_string()
        .map(String::into_bytes)
        .or_else(|| read_bytes(value))
        .ok_or_else(|| Fault {
            code: "ERR_INVALID_ARG_TYPE",
            ..Fault::type_error("The password must be of type string or an instance of Buffer")
        })
}

/// The options argument. It stays rooted, because reading a field allocates.
struct Options {
    value: perry_ffi::TransientRootedNanbox,
    _scope: TransientRootScope,
}

impl Options {
    #[inline(always)]
    fn new(bits: i64) -> Self {
        let scope = TransientRootScope::enter();
        Self {
            value: scope.root_nanbox(f64::from_bits(bits as u64)),
            _scope: scope,
        }
    }

    fn field(&self, name: &str) -> JsValue {
        object_field_by_name(JsValue::from_bits(self.value.get().to_bits()), name)
    }

    /// The original converts whatever it gets to an unsigned integer. A value
    /// that this would change is refused, so that no other cost is used.
    fn number(&self, name: &str, default: u32) -> Result<f64, Fault> {
        let value = self.field(name);
        if value.is_undefined() {
            return Ok(f64::from(default));
        }
        if !value.is_number() {
            return Err(Fault::type_error(format!("{name} must be a number")));
        }
        let number = value.to_number();
        let whole = number.is_infinite() || number.fract() == 0.0;
        if number < 0.0 || !whole {
            return Err(Fault::range(format!(
                "{name} must be a non-negative integer"
            )));
        }
        Ok(number)
    }

    fn buffer(&self, name: &str) -> Result<Option<Vec<u8>>, Fault> {
        let value = self.field(name);
        if value.is_undefined() {
            return Ok(None);
        }
        match read_bytes(value) {
            Some(bytes) => Ok(Some(bytes)),
            None => Err(Fault::type_error(format!("{name} must be a Buffer"))),
        }
    }

    fn flag(&self, name: &str) -> bool {
        let value = self.field(name);
        if value.is_number() {
            let number = value.to_number();
            return number != 0.0 && !number.is_nan();
        }
        !(value.is_undefined() || value.is_null() || value.bits() == JsValue::FALSE.bits())
            && value.to_owned_string().is_none_or(|text| !text.is_empty())
    }

    fn costs(&self) -> Result<Costs, Fault> {
        Ok(Costs {
            memory: self.number("memoryCost", 1 << 16)?,
            time: self.number("timeCost", 3)?,
            lanes: self.number("parallelism", 4)?,
            version: self.number("version", 0x13)?,
        })
    }
}

#[derive(PartialEq)]
struct Costs {
    memory: f64,
    time: f64,
    lanes: f64,
    version: f64,
}

/// One derivation, owned, so that it can cross to the pool.
struct Job {
    password: Vec<u8>,
    salt: Vec<u8>,
    secret: Vec<u8>,
    data: Vec<u8>,
    length: usize,
    algorithm: f64,
    costs: Costs,
}

impl Job {
    /// The checks of the reference library, in its order.
    fn run(&self) -> Result<Vec<u8>, Fault> {
        let Costs {
            memory,
            time,
            lanes,
            version,
        } = self.costs;
        if self.length < 4 {
            return Err(Fault::error("Output is too short"));
        }
        if self.salt.len() < argon2::MIN_SALT_LEN {
            return Err(Fault::error("Salt is too short"));
        }
        let data = AssociatedData::new(&self.data).map_err(|_| {
            Fault::error(format!(
                "associatedData may have {} bytes at most",
                AssociatedData::MAX_LEN
            ))
        })?;
        if memory < 8.0 || memory < 8.0 * lanes {
            return Err(Fault::error("Memory cost is too small"));
        }
        if memory > f64::from(u32::MAX) {
            return Err(Fault::error("Memory cost is too large"));
        }
        if time < 1.0 {
            return Err(Fault::error("Time cost is too small"));
        }
        if time > f64::from(u32::MAX) {
            return Err(Fault::error("Time cost is too large"));
        }
        if lanes < 1.0 {
            return Err(Fault::error("Too few lanes"));
        }
        if lanes > f64::from(argon2::Params::MAX_P_COST) {
            return Err(Fault::error("Too many lanes"));
        }
        let Some(&(_, _, algorithm)) = ALGORITHMS.iter().find(|entry| entry.0 == self.algorithm)
        else {
            return Err(Fault::error("There is no such version of Argon2"));
        };
        let version = match version {
            16.0 => Version::V0x10,
            19.0 => Version::V0x13,
            _ => return Err(Fault::error("version must be 16 or 19")),
        };
        let fault = |error: argon2::Error| match error {
            argon2::Error::OutOfMemory => Fault::error("Memory allocation error"),
            other => Fault::error(other.to_string()),
        };
        let params = ParamsBuilder::new()
            .m_cost(memory as u32)
            .t_cost(time as u32)
            .p_cost(lanes as u32)
            .output_len(self.length)
            .data(data)
            .build()
            .map_err(fault)?;
        let mut out = vec![0; self.length];
        Argon2::new_with_secret(&self.secret, algorithm, version, params)
            .and_then(|argon2| argon2.hash_password_into(&self.password, &self.salt, &mut out))
            .map_err(fault)?;
        Ok(out)
    }
}

/// `options.type`, the identifier of the digest, the algorithm.
const ALGORITHMS: [(f64, &str, Algorithm); 3] = [
    (0.0, "argon2d", Algorithm::Argon2d),
    (1.0, "argon2i", Algorithm::Argon2i),
    (2.0, "argon2id", Algorithm::Argon2id),
];

/// Runs `job` on the pool and settles `promise` with what `deliver` makes of it.
fn derive<T: Send + 'static>(
    promise: JsPromise,
    job: Job,
    finish: impl FnOnce(&Job, Vec<u8>) -> T + Send + 'static,
    deliver: impl FnOnce(JsPromise, T) + 'static,
) {
    pool::submit_or_run_inline(
        move || job.run().map(|hash| finish(&job, hash)),
        move |outcome| match outcome {
            pool::Outcome::Done(Ok(value)) => deliver(promise, value),
            pool::Outcome::Done(Err(fault)) => fault.reject(promise),
            pool::Outcome::Cancelled => promise.reject_string("argon2 was cancelled"),
            pool::Outcome::Failed => promise.reject_string("argon2 failed"),
        },
    );
}

fn read_hash(password: i64, options: i64) -> Result<(Job, bool), Fault> {
    let password = read_password(JsValue::from_bits(password as u64));
    let options = Options::new(options);
    let length = options.number("hashLength", 32)?;
    let costs = options.costs()?;
    let too_large = |name| Err(Fault::range(format!("{name} is too large")));
    if length > f64::from(u32::MAX) {
        return too_large("Hash length");
    }
    if costs.memory > f64::from(u32::MAX) {
        return too_large("Memory cost");
    }
    if costs.time > f64::from(u32::MAX) {
        return too_large("Time cost");
    }
    if costs.lanes > f64::from(argon2::Params::MAX_P_COST) {
        return too_large("Parallelism");
    }
    let salt = if options.field("salt").is_null() {
        None
    } else {
        options.buffer("salt")?
    };
    let salt = match salt {
        Some(salt) => salt,
        None => {
            let mut salt = vec![0; 16];
            getrandom::fill(&mut salt).map_err(|error| Fault::error(error.to_string()))?;
            salt
        }
    };
    let job = Job {
        password: password?,
        salt,
        secret: options.buffer("secret")?.unwrap_or_default(),
        data: options.buffer("associatedData")?.unwrap_or_default(),
        length: length as usize,
        algorithm: options.number("type", 2)?,
        costs,
    };
    Ok((job, options.flag("raw")))
}

/// `argon2.hash(password, options?) -> Promise<string>`, or `Promise<Buffer>`
/// with `raw`. Both arguments are NaN-boxed bits (`NA_JSV`).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_argon2_hash(password: i64, options: i64) -> *mut Promise {
    // Read first: a getter of the options can run JavaScript.
    let request = read_hash(password, options);
    let promise = JsPromise::new();
    let raw_promise = promise.as_raw();
    match request {
        Err(fault) => fault.reject(promise),
        Ok((job, true)) => derive(
            promise,
            job,
            |_, hash| hash,
            |promise, hash| {
                promise.resolve_with(move || bytes::from_vec(bytes::Brand::Buffer, hash));
            },
        ),
        Ok((job, false)) => derive(promise, job, digest::format, |promise, text| {
            promise.resolve_string(&text);
        }),
    }
    raw_promise
}

/// `None` for a digest of another algorithm, which verifies nothing.
fn read_verify(digest: i64, password: i64, options: i64) -> Result<Option<(Job, Vec<u8>)>, Fault> {
    let text = JsValue::from_bits(digest as u64).to_owned_string();
    let password = read_password(JsValue::from_bits(password as u64));
    let secret = Options::new(options).buffer("secret")?;
    let digest = Digest::parse(text.as_deref().unwrap_or_default())?;
    let Some(&(algorithm, _, _)) = ALGORITHMS.iter().find(|entry| entry.1 == digest.id) else {
        return Ok(None);
    };
    let (memory, time, lanes) = digest.costs()?;
    let (Some(salt), Some(hash)) = (digest.salt, digest.hash) else {
        return Err(Fault::type_error("digest has no salt and hash"));
    };
    let job = Job {
        password: password?,
        salt,
        secret: secret.unwrap_or_default(),
        data: digest.data,
        length: hash.len(),
        algorithm,
        costs: Costs {
            memory,
            time,
            lanes,
            version: digest.version.unwrap_or(16.0),
        },
    };
    Ok(Some((job, hash)))
}

/// `argon2.verify(digest, password, options?) -> Promise<boolean>`. The
/// arguments are NaN-boxed bits (`NA_JSV`).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_argon2_verify(
    digest: i64,
    password: i64,
    options: i64,
) -> *mut Promise {
    let request = read_verify(digest, password, options);
    let promise = JsPromise::new();
    let raw_promise = promise.as_raw();
    match request {
        Err(fault) => fault.reject(promise),
        Ok(None) => promise.resolve_bool(false),
        Ok(Some((job, expected))) => derive(
            promise,
            job,
            // Every byte is compared, so the time does not tell where they differ.
            move |_, hash| {
                let pairs = hash.iter().zip(&expected);
                pairs.fold(0, |difference, (a, b)| {
                    std::hint::black_box(difference | (a ^ b))
                }) == 0
            },
            JsPromise::resolve_bool,
        ),
    }
    raw_promise
}

fn needs_rehash(digest: i64, options: i64) -> Result<bool, Fault> {
    let text = JsValue::from_bits(digest as u64).to_owned_string();
    let wanted = Options::new(options).costs()?;
    let digest = Digest::parse(text.as_deref().unwrap_or_default())?;
    let (memory, time, lanes) = digest.costs()?;
    let found = Costs {
        memory,
        time,
        lanes,
        version: digest.version.unwrap_or(f64::NAN),
    };
    Ok(found != wanted)
}

/// `argon2.needsRehash(digest, options?) -> boolean`, NaN-boxed (`NR_F64`).
/// The arguments are NaN-boxed bits (`NA_JSV`).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_argon2_needs_rehash(digest: i64, options: i64) -> f64 {
    match needs_rehash(digest, options) {
        Ok(answer) => JsValue::from_bool(answer).to_abi(),
        Err(Fault {
            kind,
            code,
            message,
        }) => throw_with_code(&message, code, kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            password: b"password".to_vec(),
            salt: b"0123456789abcdef".to_vec(),
            secret: Vec::new(),
            data: Vec::new(),
            length: 32,
            algorithm: 2.0,
            costs: Costs {
                memory: 8.0,
                time: 1.0,
                lanes: 1.0,
                version: 19.0,
            },
        }
    }

    fn message(job: &Job) -> String {
        job.run().err().expect("the job must be refused").message
    }

    /// The crate takes less associated data than the reference library, and
    /// only the two versions that exist.
    #[test]
    fn what_the_crate_cannot_do_is_named() {
        let long = Job {
            data: vec![1; 33],
            ..job()
        };
        assert_eq!(message(&long), "associatedData may have 32 bytes at most");
        let mut unknown = job();
        unknown.costs.version = 17.0;
        assert_eq!(message(&unknown), "version must be 16 or 19");
        assert!(job().run().is_ok());
    }

    #[test]
    fn an_option_that_would_be_changed_is_refused_by_name() {
        for (value, expected) in [
            (
                JsValue::from_number(2.5),
                "timeCost must be a non-negative integer",
            ),
            (
                JsValue::from_number(-1.0),
                "timeCost must be a non-negative integer",
            ),
            (
                JsValue::from_number(f64::NAN),
                "timeCost must be a non-negative integer",
            ),
            (JsValue::TRUE, "timeCost must be a number"),
        ] {
            let object = perry_ffi::alloc_null_proto_object(&[("timeCost", value)]);
            let options = Options::new(object.bits() as i64);
            let fault = options.costs().err().expect("the option must be refused");
            assert_eq!(fault.message, expected);
        }
    }
}
