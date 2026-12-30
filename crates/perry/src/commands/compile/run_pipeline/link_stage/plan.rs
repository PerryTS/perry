//! What the link stage works out from its inputs before the linker runs, kept
//! for the next build of the same output.
//!
//! The static shape seed unit, the atom image and the missing-symbol scan are
//! functions of the link's objects, its archives and a few program tables;
//! computing them reads every object and archive. One slot per product and
//! output holds the last result under the digest of everything it was
//! computed from, and is reused only when that digest is equal: any changed
//! object, archive, table, option, codegen environment variable or compiler
//! is another digest. A slot is overwritten, so the store does not grow.
//!
//! Changed files often say the same of what a product takes from them (an
//! edited function body names no new key): a product may also be named by what
//! was read, and is then made again only when that differs.
//!
//! `PERRY_INCR_VERIFY=1` (and `PERRY_DEV_VERIFY=1`) computes a reused product
//! again and stops the compile when it differs.

use super::super::*;
use sha2::{Digest, Sha256};

/// One product's inputs, hashed as they are named.
pub(super) struct Inputs(Sha256);

impl Inputs {
    /// The digest of what `feed` names.
    pub(super) fn digest(feed: impl FnOnce(&mut Self)) -> String {
        let mut inputs = Self(Sha256::new());
        feed(&mut inputs);
        perry_codec::hex::encode(inputs.0.finalize())
    }

    pub(super) fn field(&mut self, name: &str, value: &str) -> &mut Self {
        for part in [name, value] {
            self.0.update((part.len() as u64).to_le_bytes());
            self.0.update(part.as_bytes());
        }
        self
    }

    /// `value`'s `Debug` text, hashed without building it.
    pub(super) fn debug(&mut self, name: &str, value: &dyn std::fmt::Debug) -> &mut Self {
        struct Sink(Sha256);
        impl std::fmt::Write for Sink {
            fn write_str(&mut self, text: &str) -> std::fmt::Result {
                self.0.update(text.as_bytes());
                Ok(())
            }
        }
        let mut sink = Sink(Sha256::new());
        let written = std::fmt::Write::write_fmt(&mut sink, format_args!("{value:?}"));
        written.expect("hashing cannot fail");
        self.field(name, &perry_codec::hex::encode(sink.0.finalize()))
    }

    /// `paths` by content, in order. False when one cannot be read. No product
    /// takes anything from an archive's debug sections.
    pub(super) fn files(&mut self, name: &str, paths: &[PathBuf]) -> bool {
        self.field(name, &paths.len().to_string());
        paths.iter().all(|path| {
            let digest = super::super::super::link::input_file_digest(path, false);
            digest.is_some_and(|digest| {
                self.field(name, &digest);
                true
            })
        })
    }

    /// The objects at `paths`: by the fingerprint codegen gave one, else by
    /// content.
    pub(super) fn objects(&mut self, paths: &[PathBuf], fingerprints: &[Option<String>]) -> bool {
        self.field("objects", &paths.len().to_string());
        paths.iter().enumerate().all(|(index, path)| {
            match fingerprints.get(index).and_then(Option::as_ref) {
                Some(fingerprint) => {
                    self.field("object", fingerprint);
                    true
                }
                None => self.files("object-file", std::slice::from_ref(path)),
            }
        })
    }
}

pub(super) struct LinkPlan {
    /// `<cache>/link/<target>/<output>`, extended by each product's name;
    /// `None` when nothing is kept.
    slots: Option<PathBuf>,
    inputs: Sha256,
    verify: bool,
}

/// Names in the inputs all that a product takes of what was read.
type NameFound<'a, T> = &'a dyn Fn(&mut Inputs, &T);

impl LinkPlan {
    pub(super) fn new(
        ctx: &CompilationContext,
        args: &CompileArgs,
        target: Option<&str>,
        enabled: bool,
    ) -> Self {
        let off = std::env::var("PERRY_NO_LINK_CACHE").as_deref() == Ok("1")
            || perry_codegen::fallback_diag::enabled();
        let output = std::env::current_dir()
            .unwrap_or_default()
            .join(args.output.as_deref().unwrap_or(&args.input));
        let slots = (enabled && !off).then(|| {
            ctx.cache_dir
                .join("link")
                .join(target.unwrap_or("native"))
                .join(format!(
                    "{:016x}",
                    object_cache::djb2_hash(output.to_string_lossy().as_bytes())
                ))
        });
        let mut inputs = Inputs(Sha256::new());
        inputs
            .field("schema", "perry-link-plan-v2")
            .field("perry", &format!("{:016x}", object_cache::perry_build_id()))
            .field("version", env!("CARGO_PKG_VERSION"))
            .field("target", target.unwrap_or("native"))
            .field("output-type", &args.output_type)
            .field("unloadable", &args.unloadable_image.to_string());
        let seed_verify = "PERRY_SEED_IMAGE_VERIFY";
        for name in super::super::super::compile_env::COMPILE_ENV_VARS
            .iter()
            .copied()
            .chain([seed_verify])
            .filter(|name| *name != "PATH")
        {
            inputs.debug(
                name,
                &super::super::super::compile_env::compile_env_value(name),
            );
        }
        Self {
            slots,
            inputs: inputs.0,
            verify: super::super::super::incr_verify::enabled()
                || super::super::super::dev_session::verify_requested(),
        }
    }

    /// The product `name`: the slot's bytes when it was made from the inputs
    /// `feed` names, else `make`'s, kept for the next build. `feed` says
    /// whether it could name them all.
    pub(super) fn product(
        &self,
        name: &str,
        feed: impl FnOnce(&mut Inputs) -> bool,
        make: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        self.product_of_read(name, feed, || Ok(()), None, |()| make())
    }

    /// [`Self::product`] of something `read` finds in the files `feed` names:
    /// other files in which it finds the same (`found` names all that `make`
    /// takes) make the same product, so the slot's bytes are taken then too.
    pub(super) fn product_of_read<T>(
        &self,
        name: &str,
        feed: impl FnOnce(&mut Inputs) -> bool,
        read: impl FnOnce() -> Result<T>,
        found: Option<NameFound<'_, T>>,
        make: impl FnOnce(T) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let Some(slots) = &self.slots else {
            return make(read()?);
        };
        let mut inputs = Inputs(self.inputs.clone());
        inputs.field("product", name);
        let start = Inputs(inputs.0.clone());
        if !feed(&mut inputs) {
            return make(read()?);
        }
        let files = perry_codec::hex::encode(inputs.0.finalize());
        let slot = slots.with_extension(name);
        let kept = read_slot(&slot);
        if let Some(kept) = kept.as_ref().filter(|kept| kept.files == files) {
            if self.verify {
                self.check(name, &kept.bytes, make(read()?)?)?;
            }
            return Ok(kept.bytes.clone());
        }
        let input = read()?;
        let content = found.map_or_else(String::new, |found| {
            let mut inputs = start;
            found(&mut inputs, &input);
            perry_codec::hex::encode(inputs.0.finalize())
        });
        let same = kept.filter(|kept| !content.is_empty() && kept.content == content);
        let bytes = match same {
            Some(kept) => {
                if self.verify {
                    self.check(name, &kept.bytes, make(input)?)?;
                }
                kept.bytes
            }
            None => make(input)?,
        };
        let made = Slot {
            files,
            content,
            bytes,
        };
        write_slot(&slot, &made);
        Ok(made.bytes)
    }

    fn check(&self, name: &str, kept: &[u8], now: Vec<u8>) -> Result<()> {
        anyhow::ensure!(
            now == kept,
            "internal error, dev session: the kept link product '{name}' differs from a new one"
        );
        Ok(())
    }
}

/// A product as the last build left it.
struct Slot {
    /// The digest of the files it was made from.
    files: String,
    /// The digest of what was read in them, empty when nothing names it.
    content: String,
    bytes: Vec<u8>,
}

/// `<files> <content> <SHA-256 of the bytes>\n<bytes>`.
fn read_slot(slot: &Path) -> Option<Slot> {
    let mut data = fs::read(slot).ok()?;
    let head = data.iter().position(|b| *b == b'\n')?;
    let bytes = data.split_off(head + 1);
    let mut names = std::str::from_utf8(&data[..head]).ok()?.split(' ');
    let (files, content) = (names.next()?.to_owned(), names.next()?.to_owned());
    let digest = perry_codec::hex::encode(Sha256::digest(&bytes));
    (names.next() == Some(&digest) && names.next().is_none()).then_some(Slot {
        files,
        content,
        bytes,
    })
}

fn write_slot(slot: &Path, made: &Slot) {
    let Some(dir) = slot.parent() else { return };
    let digest = perry_codec::hex::encode(Sha256::digest(&made.bytes));
    let mut data = format!("{} {} {digest}\n", made.files, made.content).into_bytes();
    data.extend_from_slice(&made.bytes);
    let tmp = slot.with_extension(format!("{}.tmp", std::process::id()));
    if fs::create_dir_all(dir).is_ok() && fs::write(&tmp, data).is_ok() {
        let _ = fs::rename(&tmp, slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(dir: &Path, verify: bool) -> LinkPlan {
        LinkPlan {
            slots: Some(dir.join("out")),
            inputs: Sha256::new(),
            verify,
        }
    }

    #[test]
    fn a_product_is_reused_only_for_the_same_object_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let objects = [dir.path().join("a.o"), dir.path().join("b.o")];
        fs::write(&objects[0], b"one").unwrap();
        fs::write(&objects[1], b"two").unwrap();
        let made = std::cell::Cell::new(0);
        let build = |objects: &[PathBuf], fingerprints: &[Option<String>]| {
            let make = || {
                made.set(made.get() + 1);
                Ok(vec![made.get()])
            };
            plan(dir.path(), false)
                .product("seeds", |i| i.objects(objects, fingerprints), make)
                .unwrap()
        };
        assert_eq!(build(&objects, &[]), [1]);
        assert_eq!(build(&objects, &[]), [1]);
        // Another directory, the same objects.
        fs::create_dir(dir.path().join("sub")).unwrap();
        let moved = [dir.path().join("sub/a.o"), dir.path().join("sub/b.o")];
        fs::write(&moved[0], b"one").unwrap();
        fs::write(&moved[1], b"two").unwrap();
        assert_eq!(build(&moved, &[]), [1]);
        let swapped = [objects[1].clone(), objects[0].clone()];
        assert_eq!(build(&swapped, &[]), [2]);
        let named = [Some("cache:1".to_string()), None];
        assert_eq!(build(&objects, &named), [3]);
        fs::write(&objects[1], b"2wo").unwrap();
        assert_eq!(build(&objects, &named), [4]);
        // An input that cannot be read keeps nothing.
        let gone = [dir.path().join("gone.o")];
        assert_eq!(build(&gone, &[]), [5]);
        assert_eq!(build(&gone, &[]), [6]);
    }

    #[test]
    fn a_product_is_reused_while_its_files_say_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let object = dir.path().join("a.o");
        let made = std::cell::Cell::new(0);
        let build = |bytes: &str, verify| {
            fs::write(&object, bytes).unwrap();
            plan(dir.path(), verify).product_of_read(
                "atoms",
                |key| key.files("object", std::slice::from_ref(&object)),
                || Ok(bytes[..1].to_owned()),
                Some(&|key: &mut Inputs, first: &String| {
                    key.field("first", first);
                }),
                |first| {
                    made.set(made.get() + 1);
                    Ok(first.into_bytes())
                },
            )
        };
        assert_eq!(build("a1", false).unwrap(), b"a");
        assert_eq!(build("a2", false).unwrap(), b"a");
        assert_eq!(build("a2", false).unwrap(), b"a");
        assert_eq!(made.get(), 1);
        assert_eq!(build("b2", false).unwrap(), b"b");
        assert_eq!(made.get(), 2);
        // Compared both for equal files and for equal content.
        assert_eq!(build("b2", true).unwrap(), b"b");
        assert_eq!(build("b3", true).unwrap(), b"b");
        assert_eq!(made.get(), 4);
    }

    #[test]
    fn a_damaged_slot_is_not_used_and_the_check_finds_a_wrong_one() {
        let dir = tempfile::tempdir().unwrap();
        let get = |verify, value: u8| {
            plan(dir.path(), verify).product("atoms", |_| true, || Ok(vec![value; 4]))
        };
        assert_eq!(get(false, 1).unwrap(), [1; 4]);
        assert_eq!(get(false, 2).unwrap(), [1; 4]);
        assert_eq!(get(true, 1).unwrap(), [1; 4]);
        assert!(get(true, 2).is_err());
        let slot = dir.path().join("out.atoms");
        let mut data = fs::read(&slot).unwrap();
        *data.last_mut().unwrap() = 9;
        fs::write(&slot, data).unwrap();
        assert_eq!(get(false, 3).unwrap(), [3; 4]);
    }
}
