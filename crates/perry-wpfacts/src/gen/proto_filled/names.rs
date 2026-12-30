//! The local and function ids one expression names itself (its children and a
//! closure's body are the walk's, `perry_hir::tdz_check::for_each_expr_in`).

use perry_hir::{Expr, WithSetFallback};

/// A binding of a module: a local (`LocalId`) or a declared function (`FuncId`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum Name {
    Local(u32),
    Func(u32),
    /// The hash of a name that an expression holds as text.
    Text(u64),
}

/// `name`, held as text. Two names with one hash count as one.
pub(super) fn text(name: &str) -> Name {
    use std::hash::Hasher;
    let mut h = crate::pts::FxHasher::default();
    h.write(name.as_bytes());
    Name::Text(h.finish())
}

/// Calls `f` with each id `e` holds. No catch-all arm: an expression kind
/// that is missed here is code that reaches a constructor unseen, so a new
/// kind has to say here what it names. A kind that may name a function as if
/// it were a class gives the text. The other kinds that hold a class name are
/// in the last arm: a class whose code names a carrier closes the window
/// (`Constructor::carry`), whoever names the class.
#[rustfmt::skip]
pub(super) fn own_names(e: &Expr, f: &mut dyn FnMut(Name)) {
    match e {
        Expr::LocalGet(id)
        | Expr::LocalSet(id, _)
        | Expr::ScopedTemp { id, .. }
        | Expr::Update { id, .. }
        | Expr::ArrayPush { array_id: id, .. }
        | Expr::ArrayPushSpread { array_id: id, .. }
        | Expr::ArrayUnshift { array_id: id, .. }
        | Expr::ArraySplice { array_id: id, .. }
        | Expr::ArrayCopyWithin { array_id: id, .. }
        | Expr::ArrayPop(id)
        | Expr::ArrayShift(id)
        | Expr::SetAdd { set_id: id, .. }
        | Expr::AwaitSite { site: id, .. } => f(Name::Local(*id)),
        Expr::FuncRef(id) => f(Name::Func(*id)),
        Expr::New { class_name: n, .. }
        | Expr::InstanceOf { ty: n, .. }
        | Expr::ClassRef(n)
        | Expr::ThisProvenClass(n)
        | Expr::ClassMethodHome { class_name: n, .. }
        | Expr::StaticFieldGet { class_name: n, .. }
        | Expr::StaticFieldSet { class_name: n, .. }
        | Expr::StaticMethodCall { class_name: n, .. }
        | Expr::RegisterPrototypeMethod { class_name: n, .. }
        | Expr::RegisterClassParentDynamic { class_name: n, .. }
        | Expr::ExternFuncRef { name: n, .. }
        | Expr::JsNew { class_name: n, .. } => f(text(n)),
        Expr::Closure { captures, mutable_captures, .. } => {
            captures.iter().chain(mutable_captures).for_each(|&id| f(Name::Local(id)))
        }
        Expr::ClassExprFresh { evaluation_owner, .. } => {
            evaluation_owner.iter().for_each(|&id| f(Name::Local(id)))
        }
        Expr::LinkGeneratorPrototype { i32_controls, i1_controls, .. } => {
            i32_controls.iter().chain(i1_controls).for_each(|&id| f(Name::Local(id)))
        }
        Expr::WithSet { fallback, .. } => match fallback {
            WithSetFallback::Local(id) | WithSetFallback::ThrowConstAssignment(id) => {
                f(Name::Local(*id))
            }
            WithSetFallback::ThrowReferenceError | WithSetFallback::Ignore => {}
        },
        Expr::Undefined | Expr::Null | Expr::Bool(..) | Expr::Number(..) | Expr::Integer(..) |
        Expr::BigInt(..) | Expr::String(..) | Expr::WtfString(..) | Expr::I18nString { .. } |
        Expr::GlobalGet(..) | Expr::GlobalSet(..) | Expr::WithGet { .. } | Expr::Binary { .. } |
        Expr::Unary { .. } | Expr::Compare { .. } | Expr::Logical { .. } | Expr::Call { .. } |
        Expr::RegionCall { .. } | Expr::CallSpread { .. } | Expr::SuperCallSpread(..) |
        Expr::NativeModuleRef(..) | Expr::NativeMethodCall { .. } | Expr::PropertyGet { .. } |
        Expr::PropertySet { .. } | Expr::PropertyUpdate { .. } | Expr::IndexGet { .. } |
        Expr::RegionOut { .. } | Expr::IndexSet { .. } | Expr::IndexUpdate { .. } |
        Expr::Object(..) | Expr::LiteralChunks(..) | Expr::LiteralChunkObject |
        Expr::LiteralSlotInit { .. } | Expr::ObjectSpread { .. } | Expr::ObjectAssign { .. } |
        Expr::Array(..) | Expr::ArraySpread(..) | Expr::Conditional { .. } | Expr::TypeOf(..) |
        Expr::Void(..) | Expr::In { .. } | Expr::PrivateLexicalBrand(..) |
        Expr::PrivateLexicalBrandPush(..) | Expr::PrivateLexicalBrandPop |
        Expr::PrivateBrandCheck { .. } | Expr::PrivateGuard { .. } | Expr::Await(..) |
        Expr::Yield { .. } | Expr::NewDynamic { .. } | Expr::NewDynamicSpread { .. } |
        Expr::NewTarget | Expr::EnumMember { .. } | Expr::EnumImage { .. } |
        Expr::ClassStaticSymbolSet { .. } | Expr::RegisterClassCaptures { .. } |
        Expr::RefreshClassExprCaptures { .. } | Expr::ClassEnvGet { .. } |
        Expr::ClassEnvSet { .. } | Expr::ClassEnvStamp { .. } | Expr::ClassEnvCurrent { .. } |
        Expr::ClassCaptureValue { .. } | Expr::RegisterClassStaticSymbol { .. } |
        Expr::RegisterClassComputedMethod { .. } | Expr::RegisterClassComputedAccessor { .. } |
        Expr::ClassIsFirstEvaluation { .. } | Expr::SetFunctionPrototype { .. } |
        Expr::RegisterFunctionPrototypeMethod { .. } | Expr::GetFunctionPrototypeMethod { .. } |
        Expr::This | Expr::SuperCall(..) | Expr::SuperMethodCall { .. } |
        Expr::SuperMethodCallSpread { .. } | Expr::SuperPropertyGet { .. } |
        Expr::SuperPropertySet { .. } | Expr::ObjectSuperPropertyGet { .. } |
        Expr::ObjectSuperPropertySet { .. } | Expr::ObjectSuperMethodCall { .. } |
        Expr::EnvGet(..) | Expr::EnvGetDynamic(..) | Expr::ProcessEnv | Expr::GlobalThisExpr |
        Expr::NamespacePatched(..) | Expr::ModuleTopThis | Expr::ProcessUptime |
        Expr::ProcessCwd | Expr::ProcessArgv | Expr::ProcessMemoryUsage | Expr::ProcessPid |
        Expr::ProcessPpid | Expr::ProcessVersion | Expr::ProcessVersions |
        Expr::ProcessHrtimeBigint | Expr::ProcessHrtime(..) | Expr::ProcessNextTick { .. } |
        Expr::ProcessOn { .. } | Expr::ProcessOnce { .. } | Expr::ProcessChdir(..) |
        Expr::ProcessKill { .. } | Expr::ProcessExit(..) | Expr::ProcessAbort |
        Expr::ProcessUmask(..) | Expr::ProcessThreadCpuUsage(..) | Expr::ProcessAvailableMemory
        | Expr::ProcessConstrainedMemory | Expr::ProcessPosixCredential(..) |
        Expr::ProcessEmitWarning(..) | Expr::ProcessCpuUsage(..) | Expr::ProcessResourceUsage |
        Expr::ProcessActiveResourcesInfo | Expr::ProcessTitle | Expr::ProcessSetTitle(..) |
        Expr::ProcessStdin | Expr::ProcessStdout | Expr::ProcessStderr |
        Expr::ProcessStdinSetRawMode(..) | Expr::ProcessStdinOn { .. } |
        Expr::ProcessStdinRemoveListener { .. } | Expr::ProcessStdinLifecycle(..) |
        Expr::ProcessStdoutOn { .. } | Expr::ProcessStdinIsTTY | Expr::ProcessStdoutIsTTY |
        Expr::ProcessStderrIsTTY | Expr::ProcessStdoutColumns | Expr::ProcessStdoutRows |
        Expr::TtyIsAtty(..) | Expr::FsReadFileSync(..) | Expr::FsWriteFileSync(..) |
        Expr::FsExistsSync(..) | Expr::FsMkdirSync(..) | Expr::FsUnlinkSync(..) |
        Expr::FsAppendFileSync(..) | Expr::FsReadFileBinary(..) | Expr::FsRmRecursive(..) |
        Expr::PathJoin(..) | Expr::PathDirname(..) | Expr::PathBasename(..) |
        Expr::PathBasenameExt(..) | Expr::PathExtname(..) | Expr::PathResolve(..) |
        Expr::PathIsAbsolute(..) | Expr::PathRelative(..) | Expr::PathNormalize(..) |
        Expr::PathParse(..) | Expr::PathFormat(..) | Expr::PathSep | Expr::PathDelimiter |
        Expr::PathToNamespacedPath(..) | Expr::PathMatchesGlob(..) | Expr::PathResolveJoin(..) |
        Expr::PathWin32Join(..) | Expr::PathWin32 { .. } | Expr::WeakRefNew(..) |
        Expr::WeakRefDeref(..) | Expr::FinalizationRegistryNew(..) |
        Expr::FinalizationRegistryRegister { .. } | Expr::FinalizationRegistryUnregister { .. }
        | Expr::ObjectDefineProperty(..) | Expr::ObjectGetOwnPropertyDescriptor(..) |
        Expr::ObjectGetOwnPropertyDescriptors(..) | Expr::ObjectGetOwnPropertyNames(..) |
        Expr::ObjectCreate(..) | Expr::ObjectFreeze(..) | Expr::ObjectSeal(..) |
        Expr::ObjectPreventExtensions(..) | Expr::ObjectIsFrozen(..) | Expr::ObjectIsSealed(..)
        | Expr::ObjectIsExtensible(..) | Expr::ObjectGetPrototypeOf(..) |
        Expr::ObjectSetPrototypeOf(..) | Expr::ObjectDefineProperties(..) |
        Expr::ObjectGetOwnPropertySymbols(..) | Expr::SymbolNew(..) | Expr::SymbolFor(..) |
        Expr::WellKnownSymbol(..) | Expr::SymbolKeyFor(..) | Expr::SymbolDescription(..) |
        Expr::RegExpEscape(..) | Expr::SymbolToString(..) | Expr::FileURLToPath(..) |
        Expr::RegExpExecIndex | Expr::RegExpExecGroups | Expr::JsonParse(..) |
        Expr::JsonParseTyped { .. } | Expr::JsonParseReviver { .. } |
        Expr::JsonParseWithReviver(..) | Expr::JsonStringify(..) |
        Expr::JsonStringifyPretty { .. } | Expr::JsonStringifyFull(..) | Expr::JsonRawJson(..) |
        Expr::JsonIsRawJson(..) | Expr::MathFloor(..) | Expr::MathCeil(..) | Expr::MathRound(..)
        | Expr::MathTrunc(..) | Expr::MathSign(..) | Expr::MathAbs(..) | Expr::MathSqrt(..) |
        Expr::MathLog(..) | Expr::MathLog2(..) | Expr::MathLog10(..) | Expr::MathPow(..) |
        Expr::MathMin(..) | Expr::MathMax(..) | Expr::MathMinSpread(..) |
        Expr::MathMaxSpread(..) | Expr::MathImul(..) | Expr::MathRandom | Expr::MathSin(..) |
        Expr::MathCos(..) | Expr::MathTan(..) | Expr::MathAsin(..) | Expr::MathAcos(..) |
        Expr::MathAtan(..) | Expr::MathAtan2(..) | Expr::MathCbrt(..) | Expr::MathHypot(..) |
        Expr::MathFround(..) | Expr::MathF16round(..) | Expr::MathClz32(..) |
        Expr::MathExpm1(..) | Expr::MathLog1p(..) | Expr::MathSinh(..) | Expr::MathCosh(..) |
        Expr::MathTanh(..) | Expr::MathAsinh(..) | Expr::MathAcosh(..) | Expr::MathAtanh(..) |
        Expr::MathExp(..) | Expr::PerformanceNow | Expr::WebAssemblyValidate(..) |
        Expr::WebAssemblyCompile(..) | Expr::WebAssemblyModuleNew(..) |
        Expr::WebAssemblyModuleExports(..) | Expr::WebAssemblyModuleImports(..) |
        Expr::WebAssemblyModuleCustomSections { .. } | Expr::WebAssemblyInstantiate { .. } |
        Expr::WebAssemblyCallExport { .. } | Expr::Atob(..) | Expr::Btoa(..) |
        Expr::TextEncoderNew | Expr::TextEncoderEncode(..) | Expr::TextEncoderEncodeInto { .. }
        | Expr::TextDecoderNew { .. } | Expr::TextDecoderDecode { .. } |
        Expr::TextDecoderEncoding(..) | Expr::TextDecoderFatal(..) |
        Expr::TextDecoderIgnoreBom(..) | Expr::EncodeURI(..) | Expr::DecodeURI(..) |
        Expr::EncodeURIComponent(..) | Expr::DecodeURIComponent(..) |
        Expr::StructuredClone { .. } | Expr::QueueMicrotask(..) | Expr::IterResultSet(..) |
        Expr::IterResultGetValue | Expr::IterResultGetDone | Expr::AsyncStepChain { .. } |
        Expr::AsyncStepResumeNow { .. } | Expr::AsyncStepDeclined(..) |
        Expr::AsyncStepAdmitted { .. } | Expr::AsyncStepDone { .. } | Expr::CurrentStepClosure |
        Expr::AsyncFirstCall { .. } | Expr::AsyncGenResume { .. } | Expr::CryptoRandomBytes(..)
        | Expr::CryptoRandomUUID | Expr::CryptoRandomUUIDv7 | Expr::CryptoSha256(..) |
        Expr::CryptoMd5(..) | Expr::WebCryptoDigest { .. } | Expr::WebCryptoImportKey { .. } |
        Expr::WebCryptoExportKey { .. } | Expr::WebCryptoSign { .. } |
        Expr::WebCryptoVerify { .. } | Expr::WebCryptoDeriveBits { .. } |
        Expr::WebCryptoDeriveKey { .. } | Expr::WebCryptoEncrypt { .. } |
        Expr::WebCryptoDecrypt { .. } | Expr::WebCryptoGenerateKey { .. } |
        Expr::WebCryptoWrapKey { .. } | Expr::WebCryptoUnwrapKey { .. } |
        Expr::CryptoRandomFillSync { .. } | Expr::OsPlatform | Expr::OsArch | Expr::OsHostname |
        Expr::OsHomedir | Expr::OsTmpdir | Expr::OsTotalmem | Expr::OsFreemem | Expr::OsUptime |
        Expr::OsType | Expr::OsRelease | Expr::OsCpus | Expr::OsNetworkInterfaces |
        Expr::OsUserInfo | Expr::OsUserInfoBuffer | Expr::OsEOL | Expr::OsDevNull |
        Expr::OsAvailableParallelism | Expr::OsEndianness | Expr::OsLoadavg | Expr::OsMachine |
        Expr::OsVersion | Expr::BufferFrom { .. } | Expr::BufferFromArrayBuffer { .. } |
        Expr::BufferAlloc { .. } | Expr::BufferAllocUnsafe(..) | Expr::BufferConcat(..) |
        Expr::BufferConcatWithLength { .. } | Expr::BufferIsBuffer(..) |
        Expr::BufferIsEncoding(..) | Expr::BufferByteLength { .. } | Expr::BufferToString { .. }
        | Expr::BufferLength(..) | Expr::BufferSlice { .. } | Expr::BufferCopy { .. } |
        Expr::BufferWrite { .. } | Expr::BufferFill { .. } | Expr::BufferEquals { .. } |
        Expr::BufferIndexGet { .. } | Expr::BufferIndexSet { .. } | Expr::Uint8ArrayNew(..) |
        Expr::Uint8ArrayFrom(..) | Expr::Uint8ArrayLength(..) | Expr::Uint8ArrayGet { .. } |
        Expr::Uint8ArraySet { .. } | Expr::TypedArrayNew { .. } | Expr::NativeArenaAlloc(..) |
        Expr::NativeArenaView { .. } | Expr::NativePodView { .. } | Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. } | Expr::PodLayoutOffsetOf { .. } |
        Expr::NativeArenaDispose(..) | Expr::NativeMemoryFillU32 { .. } |
        Expr::NativeMemoryCopy { .. } | Expr::ChildProcessExecSync { .. } |
        Expr::ChildProcessSpawnSync { .. } | Expr::ChildProcessSpawn { .. } |
        Expr::ChildProcessFork { .. } | Expr::ChildProcessExec { .. } |
        Expr::ChildProcessExecFile { .. } | Expr::ChildProcessExecFileSync { .. } |
        Expr::ChildProcessSpawnBackground { .. } | Expr::ChildProcessGetProcessStatus(..) |
        Expr::ChildProcessKillProcess(..) | Expr::FetchGetWithAuth { .. } |
        Expr::FetchPostWithAuth { .. } | Expr::NetCreateServer { .. } |
        Expr::NetCreateConnection { .. } | Expr::NetConnect { .. } | Expr::ArrayIndexOf { .. } |
        Expr::ArrayLastIndexOf { .. } | Expr::ArrayIncludes { .. } | Expr::ArraySlice { .. } |
        Expr::ArrayForEach { .. } | Expr::ArrayMap { .. } | Expr::ArrayFilter { .. } |
        Expr::ArrayFind { .. } | Expr::ArrayFindIndex { .. } | Expr::ArrayFindLast { .. } |
        Expr::ArrayFindLastIndex { .. } | Expr::ArrayAt { .. } | Expr::ArraySome { .. } |
        Expr::ArrayEvery { .. } | Expr::ArrayFlatMap { .. } | Expr::ArraySort { .. } |
        Expr::ArrayReduce { .. } | Expr::ArrayReduceRight { .. } | Expr::ArrayJoin { .. } |
        Expr::ArrayFlat { .. } | Expr::ArrayToReversed { .. } | Expr::ArrayToSorted { .. } |
        Expr::ArrayToSpliced { .. } | Expr::ArrayWith { .. } | Expr::ArrayReverseValue { .. } |
        Expr::ArrayCopyWithinValue { .. } | Expr::ArrayEntries(..) | Expr::ArrayKeys(..) |
        Expr::ArrayValues(..) | Expr::ArrayLikeMethod { .. } | Expr::StringSplit(..) |
        Expr::StringFromCharCode(..) | Expr::StringFromCharCodeSpread(..) |
        Expr::StringFromCodePoint(..) | Expr::StringRaw { .. } | Expr::StringAt { .. } |
        Expr::StringCodePointAt { .. } | Expr::MapNew | Expr::MapNewFromArray(..) |
        Expr::MapSet { .. } | Expr::MapGet { .. } | Expr::MapHas { .. } | Expr::MapDelete { .. }
        | Expr::MapSize(..) | Expr::MapClear(..) | Expr::MapEntries(..) | Expr::MapKeys(..) |
        Expr::MapValues(..) |
        Expr::SetNew | Expr::SetNewFromArray(..) | Expr::SetHas { .. } | Expr::SetDelete { .. }
        | Expr::SetSize(..) | Expr::SetClear(..) | Expr::SetValues(..)
        | Expr::Sequence(..) | Expr::BoxedPrimitiveNew { .. } | Expr::DateNow |
        Expr::DateNew(..) | Expr::DateGetTime(..) | Expr::DateToISOString(..) |
        Expr::DateGetFullYear(..) | Expr::DateGetMonth(..) | Expr::DateGetDate(..) |
        Expr::DateGetDay(..) | Expr::DateGetHours(..) | Expr::DateGetMinutes(..) |
        Expr::DateGetSeconds(..) | Expr::DateGetMilliseconds(..) | Expr::DateParse(..) |
        Expr::DateUtc(..) | Expr::DateGetUtcDay(..) | Expr::DateGetUtcFullYear(..) |
        Expr::DateGetUtcMonth(..) | Expr::DateGetUtcDate(..) | Expr::DateGetUtcHours(..) |
        Expr::DateGetUtcMinutes(..) | Expr::DateGetUtcSeconds(..) |
        Expr::DateGetUtcMilliseconds(..) | Expr::DateSetUtcFullYear { .. } |
        Expr::DateSetUtcMonth { .. } | Expr::DateSetUtcDate { .. } |
        Expr::DateSetUtcHours { .. } | Expr::DateSetUtcMinutes { .. } |
        Expr::DateSetUtcSeconds { .. } | Expr::DateSetUtcMilliseconds { .. } |
        Expr::DateSetFullYear { .. } | Expr::DateSetMonth { .. } | Expr::DateSetDate { .. } |
        Expr::DateSetHours { .. } | Expr::DateSetMinutes { .. } | Expr::DateSetSeconds { .. } |
        Expr::DateSetMilliseconds { .. } | Expr::DateSetTime { .. } | Expr::DateValueOf(..) |
        Expr::DateToString(..) | Expr::DateToDateString(..) | Expr::DateToTimeString(..) |
        Expr::DateToUTCString(..) | Expr::DateToLocaleDateString(..) |
        Expr::DateToLocaleTimeString(..) | Expr::DateToLocaleString(..) |
        Expr::DateGetTimezoneOffset(..) | Expr::DateToJSON(..) | Expr::ErrorNew(..) |
        Expr::ErrorMessage(..) | Expr::ErrorNewWithCause { .. } |
        Expr::ErrorNewWithOptions { .. } | Expr::TypeErrorNew(..) | Expr::RangeErrorNew(..) |
        Expr::ReferenceErrorNew(..) | Expr::SyntaxErrorNew(..) | Expr::AggregateErrorNew { .. }
        | Expr::UrlNew { .. } | Expr::UrlPatternNew { .. } | Expr::UrlGetHref(..) |
        Expr::UrlGetPathname(..) | Expr::UrlGetProtocol(..) | Expr::UrlGetHost(..) |
        Expr::UrlGetHostname(..) | Expr::UrlGetPort(..) | Expr::UrlGetSearch(..) |
        Expr::UrlGetHash(..) | Expr::UrlGetOrigin(..) | Expr::UrlGetSearchParams(..) |
        Expr::UrlCanParse(..) | Expr::UrlCanParseWithBase { .. } | Expr::UrlParse(..) |
        Expr::UrlParseWithBase { .. } | Expr::UrlInstanceToString(..) |
        Expr::UrlInstanceToJSON(..) | Expr::UrlSetPathname { .. } | Expr::UrlSetSearch { .. } |
        Expr::UrlSetHash { .. } | Expr::UrlSetProtocol { .. } | Expr::UrlSetHostname { .. } |
        Expr::UrlSetPort { .. } | Expr::UrlSetUsername { .. } | Expr::UrlSetPassword { .. } |
        Expr::UrlSetHref { .. } | Expr::UrlSearchParamsNew(..) |
        Expr::UrlSearchParamsMissingArgs { .. } | Expr::UrlSearchParamsGet { .. } |
        Expr::UrlSearchParamsHas { .. } | Expr::UrlSearchParamsSet { .. } |
        Expr::UrlSearchParamsAppend { .. } | Expr::UrlSearchParamsDelete { .. } |
        Expr::UrlSearchParamsToString(..) | Expr::UrlSearchParamsGetAll { .. } |
        Expr::UrlSearchParamsEntries(..) | Expr::UrlSearchParamsKeys(..) |
        Expr::UrlSearchParamsValues(..) | Expr::UrlSearchParamsSort(..) |
        Expr::UrlSearchParamsForEach { .. } | Expr::Delete(..) | Expr::RegExp { .. } |
        Expr::RegExpDynamic { .. } | Expr::StringMatch { .. } | Expr::StringMatchAll { .. } |
        Expr::StringReplace { .. } | Expr::ObjectFromEntries(..) | Expr::ObjectIs(..) |
        Expr::ObjectHasOwn(..) | Expr::ObjectKeys(..) | Expr::ForInKeys(..) |
        Expr::ObjectValues(..) | Expr::ObjectEntries(..) | Expr::ObjectGroupBy { .. } |
        Expr::MapGroupBy { .. } | Expr::ObjectRest { .. } | Expr::ArrayIsArray(..) |
        Expr::ArrayFrom(..) | Expr::ArrayFromArrayLikeHoley(..) | Expr::IteratorFrom(..) |
        Expr::TaggedTemplateStrings { .. } | Expr::TemplateRaw(..) | Expr::IteratorToArray(..) |
        Expr::GetIterator(..) | Expr::ArrayIterationPatched | Expr::GetAsyncIterator(..) |
        Expr::ForOfToArray(..) | Expr::ForAwaitToArray(..) | Expr::ArrayFromMapped { .. } |
        Expr::ParseInt { .. } | Expr::ParseFloat(..) | Expr::NumberCoerce(..) |
        Expr::BigIntCoerce(..) | Expr::StringCoerce(..) | Expr::TemplateStringCoerce(..) |
        Expr::ObjectCoerce(..) | Expr::BooleanCoerce(..) | Expr::IsNaN(..) | Expr::IsFinite(..)
        | Expr::NumberIsNaN(..) | Expr::NumberIsFinite(..) | Expr::NumberIsInteger(..) |
        Expr::NumberIsSafeInteger(..) | Expr::StaticPluginResolve(..) |
        Expr::JsLoadModule { .. } | Expr::JsGetExport { .. } | Expr::JsCallFunction { .. } |
        Expr::JsCallMethod { .. } | Expr::JsCallValue { .. } | Expr::JsGetProperty { .. } |
        Expr::JsSetProperty { .. } | Expr::JsNewFromHandle { .. } |
        Expr::JsCreateCallback { .. } | Expr::ImportMetaUrl(..) | Expr::ProxyNew { .. } |
        Expr::ProxyGet { .. } | Expr::ProxySet { .. } | Expr::ProxyHas { .. } |
        Expr::ProxyDelete { .. } | Expr::ProxyApply { .. } | Expr::ProxyConstruct { .. } |
        Expr::ProxyRevocable { .. } | Expr::ProxyRevoke(..) | Expr::ReflectGet { .. } |
        Expr::ReflectSet { .. } | Expr::PutValueSet { .. } | Expr::ReflectHas { .. } |
        Expr::ReflectDelete { .. } | Expr::ReflectOwnKeys(..) | Expr::ReflectApply { .. } |
        Expr::ReflectConstruct { .. } | Expr::ReflectDefineProperty { .. } |
        Expr::ReflectGetOwnPropertyDescriptor { .. } | Expr::ReflectGetPrototypeOf(..) |
        Expr::ReflectSetPrototypeOf { .. } | Expr::ReflectIsExtensible(..) |
        Expr::ReflectPreventExtensions(..) | Expr::ReflectDefineMetadata { .. } |
        Expr::ReflectGetMetadata { .. } | Expr::ReflectGetOwnMetadata { .. } |
        Expr::ReflectHasMetadata { .. } | Expr::ReflectHasOwnMetadata { .. } |
        Expr::ReflectGetMetadataKeys { .. } | Expr::ReflectGetOwnMetadataKeys { .. } |
        Expr::ReflectDeleteMetadata { .. } | Expr::DynamicImport { .. } | Expr::WorkerNew { .. } => {}
    }
}
