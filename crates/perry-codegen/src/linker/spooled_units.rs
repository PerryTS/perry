//! Admit at most the configured worker count of textual units into memory.
use super::*;
use crate::function_spool::SpoolSlice;

pub(crate) fn compile_spooled_units_to_object(
    units: &[SpoolSlice],
    target: Option<&str>,
) -> Result<Vec<u8>> {
    if units.is_empty() {
        return compile_ll_to_object("", target);
    }
    let native_roots = crate::codegen::helpers::native_stack_roots_enabled();
    let jobs = crate::workers::unit_workers().min(units.len()).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<Result<Vec<u8>>>>> = (0..units.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    let store = crate::unit_cache::current();
    crate::workers::scope(|threads| {
        for _ in 0..jobs {
            threads
                .spawn(std::thread::Builder::new(), || {
                    let _store = crate::unit_cache::enter(store.clone());
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= units.len() {
                            break;
                        }
                        let result = (|| {
                            let text = units[i].read().context("reading spooled codegen unit")?;
                            units[i].check()?;
                            compile_ll_to_object_with_native_roots(&text, target, native_roots)
                        })();
                        *slots[i].lock().expect("codegen-unit slot poisoned") = Some(result);
                    }
                })
                .expect("spawn unit worker");
        }
    });
    let objects = slots
        .into_iter()
        .enumerate()
        .map(|(i, slot)| {
            slot.into_inner()
                .expect("codegen-unit slot poisoned")
                .expect("every unit compiled")
                .with_context(|| {
                    format!("codegen unit {}/{} failed to compile", i + 1, units.len())
                })
        })
        .collect::<Result<Vec<_>>>()?;
    for unit in units {
        unit.check()?;
    }
    if objects.len() == 1 {
        return Ok(objects.into_iter().next().unwrap());
    }
    merge_unit_objects(&objects)
}
