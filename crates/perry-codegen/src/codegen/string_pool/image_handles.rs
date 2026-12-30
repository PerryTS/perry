use crate::block::LlBlock;
use crate::module::LlModule;
use crate::strings::StringEntry;
use crate::types::{DOUBLE, I8, I32, I64, VOID};

pub(super) fn target_uses_runtime_boxed_images(triple: &str) -> bool {
    // wasm32 cannot encode a tagged i64 pointer relocation in static data.
    // Form the handle in the existing literal-preparation function instead.
    triple.starts_with("wasm32-")
        || matches!(
            crate::codegen::target_os_of(triple),
            Some("macos" | "ios" | "tvos" | "watchos" | "visionos")
        )
}

pub(super) fn emit_runtime_boxed_image_handle(blk: &mut LlBlock, entry: &StringEntry) -> String {
    let literal = format!("@{}", super::image::name(entry));
    let header_offset = crate::target_layout::GC_HEADER_SIZE_BYTES.to_string();
    let pointer = blk.gep(crate::types::I8, &literal, &[(I64, &header_offset)]);
    let handle = blk.ptrtoint(&pointer, I64);
    blk.call(DOUBLE, "js_nanbox_string", &[(I64, &handle)])
}

pub(super) fn emit_pool_handle_store(blk: &mut LlBlock, value: &str, slot: &str, image_leaf: bool) {
    if cfg!(feature = "native-frontend-host") && !image_leaf {
        // Pool atoms are managed allocations under the external heap. Publish
        // their boxed STRING_TAG word as a precise global root before another
        // pool allocation can collect. Registration performs the root barrier.
        crate::expr::emit_root_nanbox_store_on_block(blk, value, slot);
        let address = blk.ptrtoint(slot, I64);
        blk.call_void("js_gc_register_global_root", &[(I64, &address)]);
    } else {
        // Genuine image leaves and standalone longlived pool atoms retain
        // their existing lifetime; neither needs a managed global root.
        blk.store(DOUBLE, value, slot);
    }
}

pub(super) fn emit_prepare_agent_strings(
    llmod: &mut LlModule,
    agent_strings_name: &str,
    module_prefix: &str,
    needs_preparation: bool,
    agent_strings_tls: bool,
    shared_handles: bool,
    string_chunks: &[String],
) {
    if !needs_preparation {
        llmod
            .define_function(agent_strings_name, VOID, vec![])
            .create_block("entry")
            .ret_void();
        return;
    }

    // Agents share handles that are written at run time: exactly one of them
    // stores the words, and the others wait for it. Every read follows its own
    // agent's preparation, so plain loads never race with the stores.
    let written_once = (agent_strings_tls && shared_handles).then(|| {
        let state = format!("__perry_shared_strings_state_{}", module_prefix);
        llmod.add_internal_global(&state, I8, "0");
        format!("@{state}")
    });

    // A wasm32 module may have no C library, and its waiters have no other
    // agent to give the processor to.
    let yields = written_once.is_some() && !llmod.target_triple.starts_with("wasm32-");
    if yields {
        llmod.declare_function("sched_yield", I32, &[]);
    }

    let ready = format!("__perry_agent_strings_ready_{}", module_prefix);
    if agent_strings_tls {
        llmod.add_internal_thread_local_global(&ready, I8, "0");
    } else {
        llmod.add_internal_global(&ready, I8, "0");
    }
    let prepare_strings = llmod.define_function(agent_strings_name, VOID, vec![]);
    prepare_strings.create_block("entry");
    prepare_strings.create_block("prepare");
    prepare_strings.create_block("done");
    if written_once.is_some() {
        for name in ["store", "wait", "prepared"] {
            prepare_strings.create_block(name);
        }
        if yields {
            prepare_strings.create_block("yield");
        }
    }
    let yield_label = yields.then(|| prepare_strings.block_mut(6).unwrap().label.clone());
    let prepare_label = prepare_strings.block_mut(1).unwrap().label.clone();
    let done_label = prepare_strings.block_mut(2).unwrap().label.clone();
    let blk = prepare_strings.block_mut(0).unwrap();
    let prepared = blk.load(I8, &format!("@{}", ready));
    let prepared = blk.icmp_ne(I8, &prepared, "0");
    blk.cond_br(&prepared, &done_label, &prepare_label);
    let ready_block = if let Some(state) = written_once {
        let [store_label, wait_label, prepared_label] =
            [3, 4, 5].map(|at| prepare_strings.block_mut(at).unwrap().label.clone());
        // 0: nobody stored the words, 1: an agent is storing them, 2: stored.
        let blk = prepare_strings.block_mut(1).unwrap();
        let claim = blk.fresh_reg();
        blk.emit_raw(format!(
            "{claim} = cmpxchg ptr {state}, i8 0, i8 1 acquire acquire, align 1"
        ));
        let claimed = blk.fresh_reg();
        blk.emit_raw(format!("{claimed} = extractvalue {{ i8, i1 }} {claim}, 1"));
        blk.cond_br(&claimed, &store_label, &wait_label);
        let blk = prepare_strings.block_mut(3).unwrap();
        for name in string_chunks {
            blk.call_void(name, &[]);
        }
        // GC_STORE_AUDIT(POINTER_FREE): the one-byte state of the pool, no value.
        blk.emit_raw(format!("store atomic i8 2, ptr {state} release, align 1"));
        blk.br(&prepared_label);
        let blk = prepare_strings.block_mut(4).unwrap();
        let now = blk.load_atomic_acquire(I8, &state, 1);
        let stored = blk.icmp_eq(I8, &now, "2");
        if let Some(yield_label) = yield_label {
            // The storing agent may have no processor: let it run.
            blk.cond_br(&stored, &prepared_label, &yield_label);
            let blk = prepare_strings.block_mut(6).unwrap();
            blk.call(I32, "sched_yield", &[]);
            blk.br(&wait_label);
        } else {
            blk.cond_br(&stored, &prepared_label, &wait_label);
        }
        5
    } else {
        let blk = prepare_strings.block_mut(1).unwrap();
        for name in string_chunks {
            blk.call_void(name, &[]);
        }
        1
    };
    let blk = prepare_strings.block_mut(ready_block).unwrap();
    blk.store(I8, "1", &format!("@{}", ready));
    blk.br(&done_label);
    prepare_strings.block_mut(2).unwrap().ret_void();
}
