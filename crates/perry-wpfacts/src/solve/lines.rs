//! The text forms of constraints and tokens the dumps and reports print.

use super::*;

impl Model {
    pub fn cons_line(&self, n: NodeId, c: &Cons) -> String {
        match c {
            Cons::Identity { route } => format!("identity {n} {}", route.name()),
            Cons::Detached => format!("detached {n}"),
            Cons::HasProp { key, idx, dst } => format!("hasprop {n} {key:?} {idx} {dst}"),
            Cons::OwnProp { key, idx } => format!("ownprop {n} {key:?} {idx}"),
            Cons::DeleteIdx { idx, .. } => format!("deleteidx {n} {idx}"),
            Cons::Meta { op, .. } => format!("meta {n} {op:?}"),
            Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. } => {
                format!("load {n} {} {dst}", self.key_name(*key))
            }
            Cons::ProtoKey { key, dst } => {
                format!("protokey {n} {} {dst}", self.key_name(Key::Named(*key)))
            }
            Cons::OwnValues { dst, .. } => format!("ownvalues {n} {dst}"),
            Cons::JsonOwn { t, .. } => format!("jsonown {n} {t}"),
            Cons::MapEntryAt { value, dst } => format!("mapentryat {n} {value} {dst}"),
            Cons::MapKeyed { t, node, get } => format!("mapkeyed {n} {t} {node} {get}"),
            Cons::OwnKeys { dst } => format!("ownkeys {n} {dst}"),
            Cons::OwnNames { dst } => format!("ownnames {n} {dst}"),
            Cons::OwnDescriptor { key, fields } => format!("owndescriptor {n} {key:?} {fields:?}"),
            Cons::OwnDescs { map, rest, dst } => format!("owndescs {n} {map} {rest} {dst}"),
            Cons::IndexHole => format!("indexhole {n}"),
            Cons::IndexHoleIn { key } => format!("indexholein {n} {key}"),
            Cons::IndexKept => format!("indexkept {n}"),
            Cons::LenIndex { lo, hi } => format!("lenindex {n} {lo} {hi}"),
            Cons::RestLen { lo, hi } => format!("restlen {n} {lo} {hi}"),
            Cons::LenPermuted { t } => format!("lenpermuted {n} {t}"),
            Cons::CopyLen { out } => format!("copylen {n} {out}"),
            Cons::ClassBindingGet { dst } => format!("classbindingget {n} {dst}"),
            Cons::ClassBindingSet { src } => format!("classbindingset {n} {src}"),
            Cons::CjsPublish { dst } => format!("cjspublish {n} {dst}"),
            Cons::Store { key, src, site, .. } => {
                format!("store {n} {} {src} {site}", self.key_name(*key))
            }
            Cons::Call { call } => format!("call {n} {call}"),
            Cons::CallThis { call, this } => format!("callthis {n} {call} {this}"),
            Cons::New { call } => format!("new {n} {call}"),
            Cons::NewProgram { call } => format!("newprogram {n} {call}"),
            Cons::FromArrayLike { dst } => format!("fromarraylike {n} {dst}"),
            Cons::ReflectNew { call, new_target } => format!("reflectnew {n} {call} {new_target}"),
            Cons::ReflectNewTarget { call, target } => {
                format!("reflectnewtarget {n} {call} {target}")
            }
            Cons::NewNamed { name, call } => format!(
                "newnamed {n} {} {call}",
                esc_key(&self.atoms[*name as usize])
            ),
            Cons::MCall { key, call } => format!("mcall {n} {} {call}", self.key_name(*key)),
            Cons::Chain { origin, key, act } => {
                format!("chain {n} {origin} {} {act:?}", self.key_name(*key))
            }
            Cons::TopSink { reason } => format!("top {n} {reason}"),
            Cons::InterpRuns { reason } => format!("interpruns {n} {reason}"),
            Cons::Raise { region } => format!("raise {n} {region}"),
            Cons::HandRaise { region } => format!("handraise {n} {region}"),
            Cons::RuntimeStore { reason, retained } => {
                format!("runtimestore {n} {retained} {reason}")
            }
            Cons::HandOver { reason, ctor, arg } => format!("handover {n} {reason} {ctor} {arg}"),
            Cons::OwnOnly { f, dst } => format!("ownonly {n} {f} {dst}"),
            Cons::CallerValue { dst, reason } => format!("callervalue {n} {dst} {reason}"),
            Cons::StoreOut {
                f,
                dst,
                reach,
                via,
                named,
                key,
                reason,
                ..
            } => format!(
                "storeout {n} {f} {dst} {reach} {} {} {reason}",
                via.get()
                    .map_or("-".to_string(), |v| esc_key(&self.atoms[v as usize])),
                self.key_name(Key::of_parts(*named, *key))
            ),
            Cons::ContractThis {
                tmpl,
                reason,
                statics,
                this,
            } => format!(
                "contractthis {n} {tmpl} {reason} {} {}",
                *statics as u8, *this as i64
            ),
            Cons::OverrideThis { tmpl, key, reason } => format!(
                "overridethis {n} {tmpl} {} {reason}",
                self.key_name(Key::Named(*key))
            ),
            Cons::SameObject {
                left,
                right,
                dst,
                same_binding,
                primitives,
            } => format!("sameobject {left} {right} {dst} {same_binding} {primitives}"),
            Cons::GreaterThan { left, right, dst } => format!("greaterthan {left} {right} {dst}"),
            Cons::IntegerEqual { value, dst } => format!("integerequal {n} {value} {dst}"),
            Cons::PrimEqual { lit, ne, dst } => format!("primequal {n} {lit} {ne} {dst}"),
            Cons::PrimNoneOf { kinds, strs, dst } => {
                format!("primnoneof {n} {kinds} {strs} {dst}")
            }
            Cons::TypeofValue { dst } => format!("typeofvalue {n} {dst}"),
            Cons::ProxyArmTarget {
                owner,
                index,
                proxy,
            } => format!("proxyarmtarget {n} {owner} {index} {proxy}"),
            Cons::DeclaredArm { index, kind, dst } => {
                format!("declaredarm {n} {index} {kind:?} {dst}")
            }
            Cons::Guard { test, from, dst } => format!("guard {n} {test} {from} {dst}"),
            Cons::Defined { dst } => format!("defined {n} {dst}"),
            Cons::NotNullish { dst } => format!("notnullish {n} {dst}"),
            Cons::FieldTruthy { key, test, dst } => {
                format!("fieldtruthy {n} {} {test} {dst}", self.key_name(*key))
            }
            Cons::Fulfil { dst } => format!("fulfil {n} {dst}"),
            Cons::IterSelf { dst } => format!("iterself {n} {dst}"),
            Cons::Falsy { dst } => format!("falsy {n} {dst}"),
            Cons::NotUndefined { dst } => format!("notundefined {n} {dst}"),
            Cons::NotNull { dst } => format!("notnull {n} {dst}"),
            Cons::RecordEntry { dst, of } => format!("recordentry {n} {of:?} {dst}"),
            Cons::ArrayRecordEntry { dst } => format!("arrayrecordentry {n} {dst}"),
            Cons::SpreadOther { dst } => format!("spreadother {n} {dst}"),
            Cons::SpreadPosSrc { dst } => format!("spreadpossrc {n} {dst}"),
            Cons::EventsPart { part, dst } => format!("eventspart {n} {part} {dst}"),
            Cons::SpreadForeign { tm, dst } => format!("spreadforeign {n} {dst} tm={tm}"),
            Cons::RestSpread {
                src,
                joined,
                foreign,
                d,
                ..
            } => format!("restspread {n} src={src} joined={joined} foreign={foreign} d={d}"),
            Cons::TypeIs { mask, dst } => format!("typeis {n} {mask:#x} {dst}"),
            Cons::NotBuffer { shared, dst } => format!("notbuffer {n} {dst} shared={shared}"),
            Cons::NotRegExp { dst } => format!("notregexp {n} {dst}"),
            Cons::CallableValues { dst } => format!("callablevalues {n} {dst}"),
            Cons::StackOverride { dst } => format!("stackoverride {n} {dst}"),
            Cons::NotObjectProto { dst } => format!("notobjectproto {n} {dst}"),
            Cons::MemberOf {
                src,
                arr,
                callee,
                elems,
                dst,
                includes,
            } => format!("memberof {n} {src} {arr} {callee} {elems} {dst} {includes}"),
            Cons::NotInstance { ns, hook, dst } => format!("notinstance {n} {ns:?} {hook} {dst}"),
            Cons::ProtoObjects { dst } => format!("protoobjects {n} {dst}"),
            Cons::Objects { dst } => format!("objects {n} {dst}"),
            Cons::TypeofObject { function, dst } => format!("typeofobject {n} {function} {dst}"),
            Cons::Brand { proto, dst } => format!("brand {n} {dst} proto={proto}"),
            Cons::TopIfAny { dst, from, reason } => format!(
                "topifany {n} {dst} {from} {}",
                reason.map_or(-1, |r| r as i64)
            ),
            Cons::RequireSpec { call } => format!("requirespec {n} {call}"),
            Cons::ImportSpec { call, loaders } => {
                format!("importspec {n} {call} {}", *loaders as u8)
            }
            Cons::TopIfTop { dst, reason } => format!("topiftop {n} {dst} {reason}"),
            Cons::Hard { kind, reason } => format!("hard {n} {} {reason}", kind.code()),
            Cons::DeleteKey { key, reason } => {
                format!(
                    "deletekey {n} {} {reason}",
                    esc_key(&self.atoms[*key as usize])
                )
            }
            Cons::AddsKeys => format!("addskeys {n}"),
            Cons::Miss { key } => format!("miss {n} {}", self.key_name(*key)),
            Cons::DefineKey {
                key,
                data,
                reason,
                en,
            } => {
                format!(
                    "definekey {n} {} {} {reason} {en}",
                    self.key_name(Key::Named(*key)),
                    *data as u8
                )
            }
            Cons::DefineAll {
                o,
                descs,
                value,
                site,
                reason,
                ..
            } => format!("defineall {n} {o} {descs} {value} {site} {reason}"),
            Cons::DefineDesc {
                o,
                key,
                site,
                reason,
            } => format!(
                "definedesc {n} {o} {} {site} {reason}",
                self.key_name(Key::Named(*key))
            ),
            Cons::Implicit {
                reason,
                proto,
                region,
            } => {
                format!("implicit {n} {reason} {} {region}", proto.name())
            }
            Cons::HasInstance { reason, arg } => format!("hasinstance {n} {reason} {arg}"),
            Cons::CreateProto { reason } => format!("createproto {n} {reason}"),
            Cons::ChainUnion {
                key,
                dst,
                of,
                builtin,
            } => {
                format!(
                    "chainunion {n} {} {dst} {of} {builtin}",
                    self.key_name(*key)
                )
            }
            Cons::ProtoGiven { protos } => format!("protogiven {n} {protos}"),
            Cons::ParentGiven { of } => format!("parentgiven {n} {of}"),
            Cons::ProtoClosure { dst } => format!("protoclosure {n} {dst}"),
            Cons::ProtoMethods { origin, key, call } => {
                format!("protomethods {n} {origin} {} {call}", self.key_name(*key))
            }
            Cons::AnyAccessors { origin, key, act } => {
                format!("anyaccessors {n} {origin} {} {act:?}", self.key_name(*key))
            }
            Cons::UnnamedSet {
                target,
                site,
                index,
            } => format!("unnamedset {n} {target} {site} {index}"),
            Cons::StoreTopProto { origin, src } => format!("storetopproto {n} {origin} {src}"),
            Cons::ChainSet { origin, key, of } => format!("chainset {n} {origin} {key:?} {of}"),
            Cons::ChainRecv { origin } => format!("chainrecv {n} {origin}"),
            Cons::FwdLoad {
                key,
                idx,
                dst,
                recv,
                ..
            } => format!("fwdload {n} {key:?} {idx} {dst} {recv}"),
            Cons::FwdStore {
                key,
                src,
                region,
                recv,
                ..
            } => format!("fwdstore {n} {key:?} {src} {region} {recv}"),
            Cons::DefineOwn { key, value, region } => {
                format!("defineown {n} {key:?} {value} {region}")
            }
            Cons::Super { start, key, act } => {
                format!("super {n} {start} {} {act:?}", self.key_name(*key))
            }
            Cons::SuperFrom { recv, key, act } => {
                format!("superfrom {n} {recv} {} {act:?}", self.key_name(*key))
            }
            Cons::ReflectRecv {
                target, idx, dst, ..
            } => format!("reflectrecv {n} {target} {idx} {dst}"),
            Cons::SuperCtor { class, call } => format!("superctor {n} {class} {call}"),
            Cons::SuperCtorParent {
                class,
                call,
                origin,
            } => format!("superctorparent {n} {class} {call} {origin}"),
            Cons::ThisFrom { recv } => format!("thisfrom {n} {recv}"),
            Cons::Accessor {
                holder,
                key,
                setter,
            } => {
                format!(
                    "accessor {n} {holder} {} {}",
                    self.key_name(Key::Named(*key)),
                    *setter as u8
                )
            }
            Cons::CaptureStack { call } => format!("capturestack {n} {call}"),
            Cons::AnnexBDefine { call, setter } => format!("annexbdefine {n} {call} {setter}"),
            Cons::AnnexBLookup { call, setter } => format!("annexblookup {n} {call} {setter}"),
            Cons::AccessorInstall { key, f, setter, .. } => {
                format!(
                    "accinstall {n} {} {} {}",
                    self.key_name(Key::Named(*key)),
                    self.tok_fn(*f),
                    *setter as u8
                )
            }
            Cons::ProtoFrom { src } => format!("protofrom {n} {src}"),
            Cons::BirthField { key, src, tm } => {
                format!("birthfield {n} {} {src} {tm}", self.key_name(*key))
            }
            Cons::ProtoOf { dst } => format!("protoof {n} {dst}"),
            Cons::ProtoValues { dst } => format!("protovalues {n} {dst}"),
            Cons::PlainKey { origin, act } => format!("plainkey {n} {origin} {act:?}"),
            Cons::IterNext { dst } => format!("iternext {n} {dst}"),
            Cons::NewTargetHard { reason } => format!("newtargethard {n} {reason}"),
            Cons::NativeParent {
                tm,
                expected,
                reason,
            } => format!("nativeparent {n} {tm} {expected} {reason}"),
            Cons::ShareBuffer { ta } => format!("sharebuffer {n} {ta}"),
            Cons::ConvBufferWatch { ta, look } => format!("convbufwatch {n} {ta} {look}"),
            Cons::Captures { rec, pat } => format!("captures {n} {rec} {pat}"),
            Cons::ObjTagProbe { t, key } => format!("objtagprobe {n} {t} {key}"),
            Cons::StrReplace { dst, .. } => format!("strreplace {n} {dst}"),
            Cons::StrSplit { dst, .. } => format!("strsplit {n} {dst}"),
            Cons::StrIndex { dst, .. } => format!("strindex {n} {dst}"),
            Cons::StrSubstring { dst, .. } => format!("strsubstring {n} {dst}"),
            Cons::StrAt { dst, .. } => format!("strat {n} {dst}"),
            Cons::ClassReplace { dst, .. } => format!("classreplace {n} {dst}"),
            Cons::RegExpPattern { tok } => format!("regexppattern {n} {tok}"),
            Cons::ViewedBuffer { view, fresh, share } => {
                format!("viewedbuffer {n} {view} {fresh:?} {share}")
            }
            Cons::BoundCall { reason, bound } => format!("boundcall {n} {reason} {bound}"),
            Cons::Arith { dst, .. } => format!("arith {n} {dst}"),
            Cons::Range {
                op,
                other,
                dst,
                right,
            } => format!("range {n} {} {other} {dst} {}", op.name(), *right as u8),
            Cons::Plus { str, num, .. } => format!("plus {n} {str} {num}"),
            Cons::ArrayLenArg { dst } => format!("arraylenarg {n} {dst}"),
            Cons::CaseMap { dst, upper } => format!("casemap {n} {dst} {upper}"),
            Cons::TextOp { dst, op, .. } => format!("textop {n} {dst} {op:?}"),
            Cons::ConsoleFormat {
                reason,
                agg,
                region,
            } => format!("consolefmt {n} {reason} {agg} {region}"),
            Cons::IdxLoad { idx, dst, .. } => format!("idxload {n} {idx} {dst}"),
            Cons::EnumChain { dst, of, .. } => format!("enumchain {n} {of} {dst}"),
            Cons::EnumLoad { dst, .. } => format!("enumload {n} {dst}"),
            Cons::ForInAcc { probe, .. } => format!("forinacc {n} {probe}"),
            Cons::DescriptorKey { object, fields } => {
                format!("descriptorkey {n} {object} {fields:?}")
            }
            Cons::ForInMeet { other, gate, .. } => format!("forinmeet {n} {other} {gate}"),
            Cons::IdxKey { obj, dst, .. } => format!("idxkey {n} {obj} {dst}"),
            Cons::ElemUndef { obj, key, dst } => format!("elemundef {n} {obj} {key} {dst}"),
            Cons::IdxOwnLoad { idx, dst, .. } => format!("idxownload {n} {idx} {dst}"),
            Cons::IdxOwnKey { obj, dst, .. } => format!("idxownkey {n} {obj} {dst}"),
            Cons::OwnTest { dst, at } => format!("owntest {n} {dst} {at:?}"),
            Cons::OwnGate { obj, idx, dst, .. } => {
                format!("owngate {n} {obj} {idx} {dst}")
            }
            Cons::IdxMCall { idx, call, .. } => format!("idxmcall {n} {idx} {call}"),
            Cons::IdxKeyCall {
                obj, prim, call, ..
            } => format!("idxkeycall {n} {obj} {prim} {call}"),
            Cons::ForInBody { obj, call, list } => format!("forinbody {n} {obj} {call} {list:?}"),
            Cons::ForInKeys { ft, call, list } => format!("forinkeys {n} {ft} {call} {list:?}"),
            Cons::DefineKeyed {
                o,
                reason,
                accessor,
                en,
            } => format!("definekeyed {n} {o} {reason} {} {en}", *accessor as u8),
            Cons::DeleteKeyed {
                o,
                reason,
                enum_subject,
            } => format!("deletekeyed {n} {o} {reason} {}", *enum_subject as u8),
            Cons::DeleteEnum { reason } => format!("deleteenum {n} {reason}"),
            Cons::DeleteSym { reason } => format!("deletesym {n} {reason}"),
            Cons::DeleteEnumWhen { t, key, reason } => {
                format!("deleteenumwhen {n} {t} {key:?} {reason}")
            }
            Cons::StoreKeyed {
                o, src, site, subj, ..
            } => {
                format!("storekeyed {n} {o} {src} {site} {subj}")
            }
            Cons::EnumKeyStore { o, src, from, .. } => {
                format!("enumkeystore {n} {o} {src} {from:?}")
            }
            Cons::EnumKeyAny { o, src, .. } => format!("enumkeyany {n} {o} {src}"),
            Cons::StoreIndexed { o, src, site, .. } => format!("storeindexed {n} {o} {src} {site}"),
            Cons::DefineAnyKey { .. } => {
                let d = self.define_any(c).expect("a computed define");
                format!(
                    "defineanykey {n} {} {} {} {} {} {} {} {} {} {}",
                    d.o,
                    d.key,
                    d.value,
                    d.get,
                    d.set,
                    d.site,
                    d.reason,
                    d.accessor as u8,
                    d.desc,
                    d.en
                )
            }
            Cons::AccessorKeyed { holder, f, setter } => {
                format!("accessorkeyed {n} {holder} {f} {}", *setter as u8)
            }
            Cons::ThisTo { origin } => format!("thisto {n} {origin}"),
            Cons::CallArgs { call } => format!("callargs {n} {call}"),
            Cons::RetInto { call, run } => format!("retinto {n} {call} {run}"),
            Cons::ArgInto { call, run, i } => format!("arginto {n} {call} {run} {i}"),
            Cons::Spread { into, site } => format!("spread {n} {into} {site}"),
            Cons::JsonCopy { dst, site, arr, at } => {
                format!("jsoncopy {n} {dst} {site} {arr} {at}")
            }
            Cons::SpreadFrom { src, site, .. } => format!("spreadfrom {n} {src} {site}"),
            Cons::OwnComputedKey { key, val, this } => {
                format!("owncomputedkey {n} {key} {val} {this}")
            }
            Cons::OwnProtoKey { obj, val, this } => format!("ownprotokey {n} {obj} {val} {this}"),
            Cons::ThisInst { call, ft } => format!("thisinst {n} {call} {ft}"),
            Cons::NativeThis { call, f } => format!("nativethis {n} {call} {f}"),
            Cons::WalkLive => format!("walklive {n}"),
            Cons::BuiltinCallee => format!("builtincallee {n}"),
            Cons::ProxyCallee { p } => format!("proxycallee {n} {p}"),
            Cons::HolderStep { key, pass, stop } => {
                format!("holderstep {n} {} {pass} {stop}", self.key_name(*key))
            }
            Cons::VisitHolders { origin, key, act } => {
                format!("visitholders {n} {origin} {} {act:?}", self.key_name(*key))
            }
            Cons::VisitStop { origin, key, act } => {
                format!("visitstop {n} {origin} {} {act:?}", self.key_name(*key))
            }
        }
    }

    /// One word for a token's kind (diagnostics).
    pub fn tok_kind_word(&self, t: Tok) -> &'static str {
        match &self.toks[t as usize] {
            TokKind::Obj(tm, _) => match self.tmpls[*tm as usize].kind {
                TmplKind::Class { .. } => "class instance",
                TmplKind::Lit { .. } => "literal",
                TmplKind::FnInst { .. } => "fn instance",
                TmplKind::Arr { .. } => "array",
                TmplKind::Args { .. } => "arguments object",
                TmplKind::ObjCreate { .. } => "Object.create object",
                TmplKind::BObj { .. } => "builtin object",
            },
            TokKind::Func(_, _) => "function",
            TokKind::Bound(_) => "bound function",
            TokKind::ClassObj(_) => "class",
            TokKind::Proto(_) => "prototype",
            TokKind::ModNs(_) => "module namespace",
            _ => "value",
        }
    }
}
