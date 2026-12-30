//! Link-time static shape ids (DESIGN 7.2): the births pre-pass over every
//! module and each module's slice of the program's ids.

use super::super::pass_results::{PassResult, PassResults};
use super::*;

/// The static shape ids of one module and the class ids its births name.
pub(super) type ModuleShapes = (Vec<(perry_codegen::BirthShape, u32)>, BTreeSet<u32>);

/// Each module's static shape ids and the class ids its births name,
/// completed with the object-literal shapes it imports and the prototypes of
/// the subclasses other modules declare of its classes.
pub(super) fn by_module(
    ctx: &CompilationContext,
    options: &module_options::PreparedOptions,
    module_births: Vec<(&PathBuf, Vec<perry_codegen::ModuleBirth>)>,
    static_shape_ids: &HashMap<perry_codegen::BirthShape, u32>,
    program_layouts: &perry_codegen::ProgramLayouts,
    static_shape_started: Instant,
) -> Result<HashMap<PathBuf, ModuleShapes>> {
    let prototype_class = |(shape, _): &(perry_codegen::BirthShape, u32)| match shape.proto {
        perry_codegen::BirthProto::Prototype(class, _) => Some(class),
        _ => None,
    };
    let prototypes: HashMap<u32, (&perry_codegen::BirthShape, u32)> = static_shape_ids
        .iter()
        .filter_map(|(shape, &id)| match shape.proto {
            perry_codegen::BirthProto::Prototype(class, _) => Some((class, (shape, id))),
            _ => None,
        })
        .collect();
    let below = program_layouts.classes_below();
    let static_shape_ids_by_module: HashMap<PathBuf, ModuleShapes> = module_births
        .into_iter()
        .map(|(path, births)| -> Result<_> {
            let class_ids: BTreeSet<u32> = births.iter().map(|b| b.class_id).collect();
            let mut ids: Vec<(perry_codegen::BirthShape, u32)> = births
                .into_iter()
                .filter_map(|b| static_shape_ids.get(&b.shape).map(|&id| (b.shape, id)))
                .collect();
            // Codegen counts neither a class the module declares, also one
            // whose prototype has no static layout, nor one it imports.
            let local: BTreeSet<u32> = ctx.native_modules[path]
                .classes
                .iter()
                .map(|class| class.id)
                .collect();
            let imported = options.imported_classes(path);
            let imported = imported.map_err(|error| anyhow!(error))?;
            let imported: BTreeSet<u32> =
                imported.iter().filter_map(|c| c.source_class_id).collect();
            let declared: Vec<u32> = ids.iter().filter_map(prototype_class).collect();
            for class in declared {
                let below = below.get(&class).into_iter().flatten().copied();
                let (imported, other): (Vec<u32>, Vec<u32>) = below
                    .filter(|class| !local.contains(class))
                    .partition(|class| imported.contains(class));
                for classes in [imported, other] {
                    if classes.len() <= perry_codegen::MAX_OTHER_MODULE_CLASSES {
                        let found = classes.iter().filter_map(|class| prototypes.get(class));
                        ids.extend(found.map(|(shape, id)| ((*shape).clone(), *id)));
                    }
                }
            }
            ids.sort();
            ids.dedup();
            Ok((path.clone(), (ids, class_ids)))
        })
        .collect::<Result<_>>()?;
    let static_shape_ids_by_module = {
        let mut module_seeds = static_shape_ids_by_module;
        // Complete seed inputs before options are frozen and import inputs released.
        for (path, (ids, _)) in &mut module_seeds {
            let imported = options.imported_classes(path);
            let imported = imported.map_err(|error| anyhow!(error))?;
            for object in imported
                .iter()
                .filter_map(|class| class.object_literal.as_ref())
            {
                if let Some(shape) = &object.final_shape
                    && let Some(id) = static_shape_ids.get(shape)
                {
                    ids.push((shape.clone(), *id));
                }
            }
            ids.sort();
            ids.dedup();
        }
        module_seeds
    };
    if std::env::var_os("PERRY_STATIC_SHAPE_IDS_REPORT").is_some() {
        let literal = static_shape_ids
            .keys()
            .filter(|b| b.proto == perry_codegen::BirthProto::Literal)
            .count();
        let typed = static_shape_ids
            .keys()
            .filter(|b| b.typed.is_some())
            .count();
        eprintln!(
            "perry: static shape ids: {} contents ({} literal, {} typed), {} distinct ids, {:.1} ms",
            static_shape_ids.len(),
            literal,
            typed,
            static_shape_ids.values().collect::<HashSet<_>>().len(),
            static_shape_started.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(static_shape_ids_by_module)
}

/// Link-time static shape ids for every class birth the program's modules
/// mint, and the layout ordinals derived from them.
pub(super) struct StaticShapes<'a> {
    pub(super) module_births: Vec<(&'a PathBuf, Vec<perry_codegen::ModuleBirth>)>,
    pub(super) static_shape_ids: HashMap<perry_codegen::BirthShape, u32>,
    pub(super) program_layout_ordinals: std::sync::Arc<perry_codegen::ProgramLayoutOrdinals>,
    pub(super) class_final_shapes: BTreeMap<u32, Vec<(perry_codegen::BirthShape, u32)>>,
    pub(super) program_class_shape_ids: perry_codegen::ProgramClassShapeIds,
    /// R-STATIC-BAND S3: the startup descriptors' band row candidates, one
    /// per descriptor symbol, in symbol order.
    pub(super) desc_rows: Vec<perry_codegen::layout_ordinals::DescBandRow>,
}

/// What the births pre-pass learns of one module.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModuleBirths {
    births: Vec<perry_codegen::ModuleBirth>,
    descriptor_inputs: Vec<perry_codegen::layout_ordinals::OrdinalInput>,
    desc_rows: Vec<perry_codegen::layout_ordinals::DescBandRow>,
}

/// The births of each module with what they rest on: the module's object key,
/// and what its lowering asked the whole-program stores, each site named by its
/// place in the module, as the key names it. The same code lowers a module here
/// and in its job, so what identifies the object (`object_cache`) identifies
/// the births.
pub(crate) type BirthsPass =
    PassResults<u64, Vec<(perry_codegen::read_log::Query, u64)>, ModuleBirths>;

/// The births of `hir`, for the module options `opts`.
fn births_of(
    hir: &perry_hir::Module,
    opts: &perry_codegen::CompileOptions,
) -> Result<ModuleBirths> {
    let births = perry_codegen::module_birth_shapes(hir, opts.clone())?;
    Ok(ModuleBirths {
        births,
        descriptor_inputs: perry_codegen::layout_ordinals::take_module_layout_inputs(),
        desc_rows: perry_codegen::layout_ordinals::take_module_desc_rows(),
    })
}

/// [`births_of`] the module at `path`, or those `kept` of the build before.
fn births_again(
    ctx: &CompilationContext,
    kept: &BirthsPass,
    path: &Path,
    hir: &perry_hir::Module,
    opts: &perry_codegen::CompileOptions,
) -> Result<ModuleBirths> {
    let identity = module_job::ModuleIdentity::of(ctx, path, hir, opts);
    let key = compute_object_cache_key(
        ctx.object_env(),
        opts,
        identity.object_hash,
        env!("CARGO_PKG_VERSION"),
    );
    let places = identity.places;
    let told_the_same =
        |reads: &Vec<_>| perry_codegen::read_log::changed_read(reads, opts, &places).is_none();
    kept.result(path, key, told_the_same, || {
        let log = perry_codegen::read_log::ReadLog::new(places.clone());
        let _logged = perry_codegen::read_log::enter(Some(log.clone()));
        Ok(PassResult {
            result: births_of(hir, opts)?,
            questions: log.reads(),
        })
    })
}

/// Give the prepared options of `hir` the constructor contracts and the
/// program's layouts.
pub(super) fn complete(
    ctx: &CompilationContext,
    path: &Path,
    hir: &perry_hir::Module,
    opts: &mut perry_codegen::CompileOptions,
    constructor_contracts: &perry_codegen::ResolvedConstructorContracts,
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
) {
    let prefix = compute_module_prefix(
        &path.to_string_lossy(),
        &ctx.project_root,
        &ctx.module_prefix_overrides,
    );
    constructor_contracts.apply(&prefix, hir, opts);
    opts.program_layouts = std::sync::Arc::clone(program_layouts);
}

/// What the modules of a program share before their codegen.
pub(super) struct ProgramTables<'a, A> {
    pub(super) module_pool: &'a rayon::ThreadPool,
    pub(super) constructor_contracts: &'a perry_codegen::ResolvedConstructorContracts,
    pub(super) program_layouts: &'a std::sync::Arc<perry_codegen::ProgramLayouts>,
    pub(super) program_facts: &'a Option<std::sync::Arc<perry_wpfacts::ProgramFacts>>,
    /// The symbol and the direct ABI of a class member (`AccessorSymbol`).
    pub(super) accessor_symbol: &'a A,
}

/// Finds the symbol and the direct ABI of a class member.
pub(super) trait AccessorSymbol:
    Fn(
        &str,
        u32,
        u32,
        &str,
        super::super::program_facts::Member,
    ) -> Option<(String, perry_codegen::DirectAbi)>
    + Sync
{
}

impl<F> AccessorSymbol for F where
    F: Fn(
            &str,
            u32,
            u32,
            &str,
            super::super::program_facts::Member,
        ) -> Option<(String, perry_codegen::DirectAbi)>
        + Sync
{
}

/// What the image being built can hold of the static shapes.
pub(super) struct ShapeImage<'a> {
    /// When the work on the shapes began, for the step report.
    pub(super) static_shape_started: Instant,
    pub(super) dynamic_layouts: bool,
    pub(super) layout_bands: &'a super::super::layout_bands::Mode,
    pub(super) executable: bool,
    pub(super) target: Option<&'a str>,
}

pub(super) fn assign<'a>(
    ctx: &'a CompilationContext,
    options: &mut module_options::PreparedOptions,
    tables: &ProgramTables<'_, impl AccessorSymbol>,
    exported_object_literals: &BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    >,
    program_step: &impl Fn(&str, Option<Instant>),
    image: ShapeImage<'_>,
    kept: Option<&BirthsPass>,
) -> Result<StaticShapes<'a>> {
    let &ProgramTables {
        module_pool,
        constructor_contracts,
        program_layouts,
        program_facts,
        accessor_symbol,
    } = tables;
    let ShapeImage {
        static_shape_started,
        dynamic_layouts,
        layout_bands,
        executable,
        target,
    } = image;
    let descriptor_inputs = std::sync::Mutex::new(Vec::new());
    let desc_rows = std::sync::Mutex::new(Vec::new());
    let module_births: Vec<(&PathBuf, Vec<perry_codegen::ModuleBirth>)> = module_pool
        .install(|| {
            options
                .par_iter_mut()
                .map(|(path, opts)| -> Result<_, String> {
                    let opts = opts.as_mut().map_err(|error| error.clone())?;
                    let modules = &ctx.native_modules;
                    let (path, hir_module) = modules.get_key_value(path).expect("prepared module");
                    complete(
                        ctx,
                        path,
                        hir_module,
                        opts,
                        constructor_contracts,
                        program_layouts,
                    );
                    opts.program_facts = super::super::program_facts::view_for(
                        program_facts,
                        path,
                        &accessor_symbol,
                    );
                    std::sync::Arc::make_mut(&mut opts.program_facts.elision).namespace_pair_arms =
                        ctx.patched_builtins.namespace_pairs_by_verdict().into();
                    let found = match kept {
                        Some(kept) => births_again(ctx, kept, path, hir_module, opts),
                        None => births_of(hir_module, opts),
                    }
                    .map_err(|e| format!("{}: {e:#}", path.display()))?;
                    // Module codegen gets a view of its own.
                    opts.program_facts = Default::default();
                    descriptor_inputs
                        .lock()
                        .unwrap()
                        .extend(found.descriptor_inputs);
                    desc_rows.lock().unwrap().extend(found.desc_rows);
                    Ok((path, found.births))
                })
                .collect::<Result<Vec<_>, String>>()
        })
        .map_err(|error| anyhow!(error))?;
    if let Some(kept) = kept {
        kept.finish("births", |path| ctx.native_modules.contains_key(path));
    }
    program_step("births pre-pass", Some(static_shape_started));
    // A dynamic-layout native image owns no static identities or rows: its
    // births take the runtime's dynamic publication, and its layout image is
    // the runtime catalog alone, so it can share an agent with the image that
    // owns the program rows.
    let triple = target.and_then(perry_codegen::resolve_target_triple);
    let names_by_cell =
        perry_codegen::layout_ordinals::names_words_by_cell(executable, triple.as_deref());
    let static_shape_ids = if dynamic_layouts {
        HashMap::new()
    } else {
        let contents = module_births
            .iter()
            .flat_map(|(_, b)| b.iter().map(|m| &m.shape))
            .chain(
                exported_object_literals
                    .values()
                    .filter_map(|c| c.final_shape.as_ref()),
            );
        if names_by_cell {
            perry_codegen::assign_sparse_static_shape_ids(contents)
        } else {
            perry_codegen::assign_static_shape_ids(contents)
        }
    };
    let mut ordinal_inputs = descriptor_inputs.into_inner().unwrap();
    if dynamic_layouts
        && !ordinal_inputs.is_empty()
        && !matches!(layout_bands, super::super::layout_bands::Mode::InBands(_))
    {
        let names: Vec<String> = ordinal_inputs
            .iter()
            .take(40)
            .map(|input| match &input.key {
                perry_codegen::layout_ordinals::LayoutKey::Descriptor { symbol, .. } => {
                    symbol.clone()
                }
                _ => "<identity>".to_string(),
            })
            .collect();
        return Err(anyhow!(
            "--native-dynamic-layouts: this image still emits {} static layout descriptor(s): {}",
            ordinal_inputs.len(),
            names.join(", ")
        ));
    }
    ordinal_inputs.extend(
        static_shape_ids
            .iter()
            .map(|(shape, id)| perry_codegen::layout_ordinals::identity_input(shape, *id)),
    );
    // Decision 16: each class's id as its DEFINING module assigns it. Every
    // module gets the slice it can name (its classes and stubs, plus the
    // producer classes of its short-spread candidates); the slice is in its
    // object-cache key.
    let program_class_shape_ids = perry_codegen::ProgramClassShapeIds::from_births(
        module_births.iter().flat_map(|(_, b)| b),
        &static_shape_ids,
    );
    // R-CLASS-ROW: a class with one defining module (its map entry) whose
    // instances are born on its own prototype identity.
    let class_rows: Vec<u32> = {
        let specialized: std::collections::HashSet<u32> = ctx
            .native_modules
            .values()
            .flat_map(|hir| &hir.classes)
            .filter(|class| class.specialized_from.is_some())
            .map(|class| class.id)
            .collect();
        program_class_shape_ids
            .0
            .keys()
            .copied()
            .filter(|cid| *cid < 1 << 16 && !specialized.contains(cid))
            .collect()
    };
    // R-CLASS-DECL-IMAGE: every compiled class below 2^16 has a declaration
    // constant its module defines; the program table names them all. An id two
    // modules define is an error naming both, in the band or past it (two
    // definitions of the hidden `__perry_class_decl_{cid}` would not link). A catalog-only image
    // keeps the registration call (it has no program table of its own).
    let (class_decls, surfaced_classes) = if dynamic_layouts {
        (Vec::new(), Vec::new())
    } else {
        let mut definer: std::collections::BTreeMap<u32, (&std::path::Path, bool)> =
            std::collections::BTreeMap::new();
        for (path, hir) in &ctx.native_modules {
            for class in hir.classes.iter().filter(|c| c.id != 0) {
                let surfaced = perry_codegen::layout_ordinals::declaration_surfaced(class);
                if let Some((other, _)) = definer.insert(class.id, (path.as_path(), surfaced)) {
                    return Err(anyhow!(
                        "Perry class descriptor registration error: class id {} is defined by both {} and {}",
                        class.id,
                        other.display(),
                        path.display()
                    ));
                }
            }
        }
        definer.retain(|id, _| *id < 1 << 16);
        let surfaced = definer
            .iter()
            .filter(|(_, (_, s))| *s)
            .map(|(id, _)| *id)
            .collect();
        (definer.into_keys().collect(), surfaced)
    };
    let program_layout_ordinals = std::sync::Arc::new({
        use super::super::layout_bands::Mode;
        let native = perry_codegen::layout_ordinals::native_inputs();
        let mut plan = match layout_bands {
            Mode::InBands(bands) => perry_codegen::ProgramLayoutOrdinals::assign_in_bands(
                native,
                ordinal_inputs,
                *bands,
            ),
            Mode::Reserve { reservation, .. } => {
                perry_codegen::ProgramLayoutOrdinals::assign_reserved(
                    native,
                    ordinal_inputs,
                    *reservation,
                )
            }
            Mode::Ordinary => perry_codegen::ProgramLayoutOrdinals::assign(native, ordinal_inputs),
        }
        .map_err(|error| anyhow!("layout rows: {error}"))?;
        plan.dynamic_layouts = dynamic_layouts;
        plan.class_rows = class_rows;
        plan.class_decls = class_decls;
        plan.surfaced_classes = surfaced_classes;
        // A dynamic-layout or banded image shares its rows with another image.
        plan.word_cells =
            !dynamic_layouts && matches!(layout_bands, Mode::Ordinary) && names_by_cell;
        if std::env::var_os("PERRY_LAYOUT_REPORT").is_some() {
            eprintln!("perry: layout {}", plan.row_report());
        }
        plan.check_static_rows(triple.as_deref())
            .map_err(|error| anyhow!(error))?;
        if let Mode::Reserve { receipt, .. } = layout_bands {
            super::super::layout_bands::write(receipt, &plan.bands())?;
        }
        plan
    });
    // Completed guard facts stay separate from class allocation suppliers.
    // Include a foreign class's final content in an importer's cache inputs,
    // so warm guards cannot retain an older body/rep/id assignment.
    let mut class_final_shapes: BTreeMap<u32, Vec<(perry_codegen::BirthShape, u32)>> =
        BTreeMap::new();
    for (shape, &id) in &static_shape_ids {
        if let perry_codegen::BirthProto::Class(cid) | perry_codegen::BirthProto::Prototype(cid, _) =
            shape.proto
            && shape.is_completed()
        {
            class_final_shapes
                .entry(cid)
                .or_default()
                .push((shape.clone(), id));
        }
    }
    Ok(StaticShapes {
        module_births,
        static_shape_ids,
        program_layout_ordinals,
        class_final_shapes,
        program_class_shape_ids,
        desc_rows: {
            let mut rows = desc_rows.into_inner().unwrap();
            rows.sort();
            rows.dedup_by(|a, b| a.symbol == b.symbol);
            rows
        },
    })
}
