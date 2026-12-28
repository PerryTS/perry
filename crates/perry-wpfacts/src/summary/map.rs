//! Remapping a constraint or call site: the terms of a summary (slots, call templates) into nodes and back.

use super::*;

pub(super) fn is_slot(x: NodeId) -> bool {
    x != NO_NODE && x & SLOT != 0
}

pub(super) fn act_map(
    a: ChainAct,
    n: &mut impl FnMut(NodeId) -> NodeId,
    k: &mut impl FnMut(CallId) -> CallId,
) -> ChainAct {
    match a {
        ChainAct::Lookup { dst, setter } => ChainAct::Lookup {
            dst: n(dst),
            setter,
        },
        ChainAct::Load(x, r) => ChainAct::Load(n(x), n(r)),
        ChainAct::Store(x, r) => ChainAct::Store(n(x), n(r)),
        ChainAct::Call(c) => ChainAct::Call(k(c)),
    }
}

/// Rename every node and call field of a constraint (every variant).
pub fn map_cons(
    c: &Cons,
    mut n: impl FnMut(NodeId) -> NodeId,
    mut k: impl FnMut(CallId) -> CallId,
) -> Cons {
    use Cons::*;
    match *c {
        Load { key, dst, region } => Load {
            key,
            dst: n(dst),
            region: n(region),
        },
        ExportsLoad { key, dst, region } => ExportsLoad {
            key,
            dst: n(dst),
            region: n(region),
        },
        ProtoKey { key, dst } => ProtoKey { key, dst: n(dst) },
        JsonOwn {
            t,
            reason,
            region,
            reads,
        } => JsonOwn {
            t,
            reason,
            region: n(region),
            reads: n(reads),
        },
        OwnValues { dst, region } => OwnValues {
            dst: n(dst),
            region: n(region),
        },
        OwnKeys { dst } => OwnKeys { dst: n(dst) },
        OwnNames { dst } => OwnNames { dst: n(dst) },
        OwnDescriptor { key, fields } => OwnDescriptor {
            key,
            fields: fields.map(&mut n),
        },
        OwnDescs { map, rest, dst } => OwnDescs {
            map: n(map),
            rest: n(rest),
            dst: n(dst),
        },
        IndexHole => IndexHole,
        IndexHoleIn { key } => IndexHoleIn { key: n(key) },
        IndexKept => IndexKept,
        Identity { route } => Identity { route },
        // A solve-time declaration never enters a body template (gen_kind).
        // cons_fields still visits its narrowed result when indexing the graph.
        SameObject {
            left,
            right,
            dst,
            same_binding,
            primitives,
        } => SameObject {
            left: n(left),
            right: n(right),
            dst: n(dst),
            same_binding,
            primitives,
        },
        GreaterThan { left, right, dst } => GreaterThan {
            left: n(left),
            right: n(right),
            dst: n(dst),
        },
        IntegerEqual { value, dst } => IntegerEqual { value, dst: n(dst) },
        PrimEqual { lit, ne, dst } => PrimEqual {
            lit,
            ne,
            dst: n(dst),
        },
        PrimNoneOf { kinds, strs, dst } => PrimNoneOf {
            kinds,
            strs,
            dst: n(dst),
        },
        TypeofValue { dst } => TypeofValue { dst: n(dst) },
        ProxyArmTarget {
            owner,
            index,
            proxy,
        } => ProxyArmTarget {
            owner: n(owner),
            index,
            proxy,
        },
        DeclaredArm { index, kind, dst } => DeclaredArm {
            index,
            kind,
            dst: n(dst),
        },
        Detached => Detached,
        HasProp { key, idx, dst } => HasProp {
            key,
            idx: if idx == NO_NODE { NO_NODE } else { n(idx) },
            dst: if dst == NO_NODE { NO_NODE } else { n(dst) },
        },
        OwnProp { key, idx } => OwnProp {
            key,
            idx: if idx == NO_NODE { NO_NODE } else { n(idx) },
        },
        DeleteIdx { idx, reason } => DeleteIdx {
            idx: n(idx),
            reason,
        },
        Meta { op, reason } => Meta { op, reason },
        LenIndex { lo, hi } => LenIndex { lo, hi },
        RestLen { lo, hi } => RestLen { lo, hi },
        LenPermuted { t } => LenPermuted { t },
        CopyLen { out } => CopyLen { out },
        ClassBindingGet { dst } => ClassBindingGet { dst: n(dst) },
        ClassBindingSet { src } => ClassBindingSet { src: n(src) },
        CjsPublish { dst } => CjsPublish { dst: n(dst) },
        Store {
            key,
            src,
            site,
            region,
        } => Store {
            key,
            src: n(src),
            site,
            region: n(region),
        },
        Call { call } => Call { call: k(call) },
        CallThis { call, this } => CallThis {
            call: k(call),
            this,
        },
        New { call } => New { call: k(call) },
        NewProgram { call } => NewProgram { call: k(call) },
        FromArrayLike { dst } => FromArrayLike { dst: n(dst) },
        ReflectNew { call, new_target } => ReflectNew {
            call: k(call),
            new_target: n(new_target),
        },
        ReflectNewTarget { call, target } => ReflectNewTarget {
            call: k(call),
            target,
        },
        NewNamed { name, call } => NewNamed {
            name,
            call: k(call),
        },
        MCall { key, call } => MCall { key, call: k(call) },
        Chain { origin, key, act } => Chain {
            origin,
            key,
            act: act_map(act, &mut n, &mut k),
        },
        TopSink { reason } => TopSink { reason },
        InterpRuns { reason } => InterpRuns { reason },
        Raise { region } => Raise { region: n(region) },
        HandRaise { region } => HandRaise { region: n(region) },
        RuntimeStore { reason, retained } => RuntimeStore { reason, retained },
        HandOver { reason, ctor, arg } => HandOver { reason, ctor, arg },
        OwnOnly { f, dst } => OwnOnly { f, dst: n(dst) },
        CallerValue { dst, reason } => CallerValue {
            dst: n(dst),
            reason,
        },
        StoreOut {
            f,
            dst,
            reach,
            via,
            named,
            key,
            reason,
            at,
            to,
        } => StoreOut {
            f,
            dst,
            reach,
            via,
            named,
            key,
            reason,
            at,
            to,
        },
        ContractThis {
            tmpl,
            reason,
            statics,
            this,
        } => ContractThis {
            tmpl,
            reason,
            statics,
            this,
        },
        OverrideThis { tmpl, key, reason } => OverrideThis { tmpl, key, reason },
        Guard { test, from, dst } => Guard {
            test,
            from: n(from),
            dst: n(dst),
        },
        Defined { dst } => Defined { dst: n(dst) },
        NotNullish { dst } => NotNullish { dst: n(dst) },
        FieldTruthy { key, test, dst } => FieldTruthy {
            key,
            test,
            dst: n(dst),
        },
        Fulfil { dst } => Fulfil { dst: n(dst) },
        IterSelf { dst } => IterSelf { dst: n(dst) },
        Falsy { dst } => Falsy { dst: n(dst) },
        NotUndefined { dst } => NotUndefined { dst: n(dst) },
        NotNull { dst } => NotNull { dst: n(dst) },
        RecordEntry { dst, of } => RecordEntry { dst: n(dst), of },
        ArrayRecordEntry { dst } => ArrayRecordEntry { dst: n(dst) },
        SpreadOther { dst } => SpreadOther { dst: n(dst) },
        SpreadPosSrc { dst } => SpreadPosSrc { dst: n(dst) },
        EventsPart { part, dst } => EventsPart { part, dst: n(dst) },
        SpreadForeign { tm, dst } => SpreadForeign { tm, dst: n(dst) },
        RestSpread {
            src,
            joined,
            foreign,
            d,
            region,
        } => RestSpread {
            src: n(src),
            joined: n(joined),
            foreign: n(foreign),
            d,
            region: n(region),
        },
        TypeIs { mask, dst } => TypeIs { mask, dst: n(dst) },
        ProtoObjects { dst } => ProtoObjects { dst: n(dst) },
        NotRegExp { dst } => NotRegExp { dst: n(dst) },
        NotBuffer { shared, dst } => NotBuffer {
            shared,
            dst: n(dst),
        },
        CallableValues { dst } => CallableValues { dst: n(dst) },
        StackOverride { dst } => StackOverride { dst: n(dst) },
        NotObjectProto { dst } => NotObjectProto { dst: n(dst) },
        MemberOf {
            src,
            arr,
            callee,
            elems,
            dst,
            includes,
        } => MemberOf {
            src: n(src),
            arr: n(arr),
            callee: n(callee),
            elems: n(elems),
            dst: n(dst),
            includes,
        },
        NotInstance { ns, hook, dst } => NotInstance {
            ns,
            hook: n(hook),
            dst: n(dst),
        },
        Objects { dst } => Objects { dst: n(dst) },
        TypeofObject { function, dst } => TypeofObject {
            function,
            dst: n(dst),
        },
        Brand { proto, dst } => Brand { proto, dst: n(dst) },
        TopIfAny { dst, from, reason } => TopIfAny {
            dst: n(dst),
            from: n(from),
            reason,
        },
        RequireSpec { call } => RequireSpec { call: k(call) },
        ImportSpec { call, loaders } => ImportSpec {
            call: k(call),
            loaders,
        },
        TopIfTop { dst, reason } => TopIfTop {
            dst: n(dst),
            reason,
        },
        Hard { kind, reason } => Hard { kind, reason },
        Miss { key } => Miss { key },
        DeleteKey { key, reason } => DeleteKey { key, reason },
        AddsKeys => AddsKeys,
        DefineKey {
            key,
            data,
            reason,
            en,
        } => DefineKey {
            key,
            data,
            reason,
            en: if en == NO_NODE { NO_NODE } else { n(en) },
        },
        DefineAll {
            o,
            descs,
            value,
            site,
            reason,
            got,
            this,
        } => DefineAll {
            o: n(o),
            descs: n(descs),
            value: n(value),
            site,
            reason,
            got: n(got),
            this: n(this),
        },
        DefineDesc {
            o,
            key,
            site,
            reason,
        } => DefineDesc {
            o: n(o),
            key,
            site,
            reason,
        },
        Implicit {
            reason,
            proto,
            region,
        } => Implicit {
            reason,
            proto,
            region: n(region),
        },
        HasInstance { reason, arg } => HasInstance {
            reason,
            arg: n(arg),
        },
        CreateProto { reason } => CreateProto { reason },
        ChainUnion {
            key,
            dst,
            of,
            builtin,
        } => ChainUnion {
            key,
            dst: n(dst),
            of,
            builtin,
        },
        ProtoGiven { protos } => ProtoGiven { protos: n(protos) },
        ParentGiven { of } => ParentGiven { of },
        ProtoClosure { dst } => ProtoClosure { dst: n(dst) },
        ProtoMethods { origin, key, call } => ProtoMethods {
            origin,
            key,
            call: k(call),
        },
        AnyAccessors { origin, key, act } => AnyAccessors {
            origin,
            key,
            act: act_map(act, &mut n, &mut k),
        },
        UnnamedSet {
            target,
            site,
            index,
        } => UnnamedSet {
            target,
            site,
            index,
        },
        PlainKey { origin, act } => PlainKey {
            origin,
            act: act_map(act, &mut n, &mut k),
        },
        StoreTopProto { origin, src } => StoreTopProto {
            origin,
            src: n(src),
        },
        ChainSet { origin, key, of } => ChainSet { origin, key, of },
        ChainRecv { origin } => ChainRecv { origin },
        FwdLoad {
            key,
            idx,
            dst,
            recv,
            region,
        } => FwdLoad {
            key,
            idx: if idx == NO_NODE { NO_NODE } else { n(idx) },
            dst: n(dst),
            recv,
            region: n(region),
        },
        FwdStore {
            key,
            src,
            site,
            region,
            recv,
        } => FwdStore {
            key,
            src: n(src),
            site,
            region: n(region),
            recv,
        },
        DefineOwn { key, value, region } => DefineOwn {
            key,
            value: n(value),
            region: n(region),
        },
        Super { start, key, act } => Super {
            start,
            key,
            act: act_map(act, &mut n, &mut k),
        },
        ReflectRecv {
            target,
            idx,
            dst,
            region,
        } => ReflectRecv {
            target: n(target),
            idx: n(idx),
            dst: n(dst),
            region: n(region),
        },
        SuperFrom { recv, key, act } => SuperFrom {
            recv: n(recv),
            key,
            act: act_map(act, &mut n, &mut k),
        },
        SuperCtor { class, call } => SuperCtor {
            class,
            call: k(call),
        },
        SuperCtorParent {
            class,
            call,
            origin,
        } => SuperCtorParent {
            class,
            call: k(call),
            origin,
        },
        ThisFrom { recv } => ThisFrom { recv: n(recv) },
        BirthField { key, src, tm } => BirthField {
            key,
            src: n(src),
            tm,
        },
        Accessor {
            holder,
            key,
            setter,
        } => Accessor {
            holder: n(holder),
            key,
            setter,
        },
        AccessorInstall {
            key,
            f,
            setter,
            from,
        } => AccessorInstall {
            key,
            f,
            setter,
            from: if from == NO_NODE { NO_NODE } else { n(from) },
        },
        CaptureStack { call } => CaptureStack { call: k(call) },
        AnnexBDefine { call, setter } => AnnexBDefine {
            call: k(call),
            setter,
        },
        AnnexBLookup { call, setter } => AnnexBLookup {
            call: k(call),
            setter,
        },
        ProtoFrom { src } => ProtoFrom { src: n(src) },
        ProtoOf { dst } => ProtoOf { dst: n(dst) },
        ProtoValues { dst } => ProtoValues { dst: n(dst) },
        IterNext { dst } => IterNext { dst: n(dst) },
        NewTargetHard { reason } => NewTargetHard { reason },
        NativeParent {
            tm,
            expected,
            reason,
        } => NativeParent {
            tm,
            expected,
            reason,
        },
        IdxLoad {
            idx,
            dst,
            shape,
            enumerable,
            kept,
            conv,
            region,
        } => IdxLoad {
            idx: n(idx),
            dst: n(dst),
            shape,
            enumerable,
            kept,
            conv,
            region: n(region),
        },
        EnumLoad { key, dst } => EnumLoad { key, dst: n(dst) },
        MapEntryAt { value, dst } => MapEntryAt { value, dst: n(dst) },
        EnumChain { key, dst, of, from } => EnumChain {
            key,
            dst: n(dst),
            of,
            from,
        },
        ForInAcc { key, setter, probe } => ForInAcc {
            key,
            setter,
            probe: n(probe),
        },
        DescriptorKey { object, fields } => DescriptorKey {
            object: n(object),
            fields: fields.map(&mut n),
        },
        ForInMeet { other, src, gate } => ForInMeet {
            other: if other == NO_NODE { NO_NODE } else { n(other) },
            src: n(src),
            gate: n(gate),
        },
        IdxKey {
            obj,
            origin,
            prim,
            dst,
            shape,
            region,
        } => IdxKey {
            obj,
            origin,
            prim,
            dst: n(dst),
            shape,
            region: n(region),
        },
        ElemUndef { obj, key, dst } => ElemUndef {
            obj,
            key: n(key),
            dst: n(dst),
        },
        IdxOwnLoad {
            idx,
            dst,
            shape,
            enumerable,
            region,
        } => IdxOwnLoad {
            idx: n(idx),
            dst: n(dst),
            shape,
            enumerable,
            region: n(region),
        },
        IdxOwnKey {
            obj,
            dst,
            shape,
            region,
        } => IdxOwnKey {
            obj,
            dst: n(dst),
            shape,
            region: n(region),
        },
        OwnTest { dst, at } => OwnTest { dst: n(dst), at },
        OwnGate {
            obj,
            idx,
            dst,
            shape,
            enumerable,
            region,
        } => OwnGate {
            obj: n(obj),
            idx: n(idx),
            dst: n(dst),
            shape,
            enumerable,
            region: n(region),
        },
        IdxMCall { idx, call, shape } => IdxMCall {
            idx: n(idx),
            call: k(call),
            shape,
        },
        IdxKeyCall {
            obj,
            prim,
            call,
            shape,
        } => IdxKeyCall {
            obj,
            prim,
            call: k(call),
            shape,
        },
        ForInBody { obj, call, list } => ForInBody {
            obj: n(obj),
            call: k(call),
            list,
        },
        ForInKeys { ft, call, list } => ForInKeys {
            ft,
            call: k(call),
            list,
        },
        DefineKeyed {
            o,
            reason,
            accessor,
            en,
        } => DefineKeyed {
            o: n(o),
            reason,
            accessor,
            en: if en == NO_NODE { NO_NODE } else { n(en) },
        },
        DeleteKeyed {
            o,
            reason,
            enum_subject,
        } => DeleteKeyed {
            o: n(o),
            reason,
            enum_subject,
        },
        DeleteEnum { reason } => DeleteEnum { reason },
        DeleteSym { reason } => DeleteSym { reason },
        DeleteEnumWhen { t, key, reason } => DeleteEnumWhen { t, key, reason },
        MapKeyed { t, node, get } => MapKeyed {
            t,
            node: n(node),
            get,
        },
        StoreKeyed {
            o,
            src,
            site,
            subj,
            region,
            copy,
        } => StoreKeyed {
            region: n(region),
            o: n(o),
            src: n(src),
            site,
            subj: if subj == NO_NODE { NO_NODE } else { n(subj) },
            copy: copy
                .get()
                .map(|mut k| {
                    k.path_gate = k.path_gate.map(&mut n);
                    k
                })
                .into(),
        },
        EnumKeyStore {
            o,
            src,
            site,
            from,
            idx,
            gate,
            origin,
            shape,
        } => EnumKeyStore {
            o: n(o),
            src: n(src),
            site,
            from,
            idx: if idx == NO_NODE { NO_NODE } else { n(idx) },
            gate: gate.get().map(&mut n).into(),
            origin,
            shape,
        },
        EnumKeyAny { o, src, site } => EnumKeyAny {
            o: n(o),
            src: n(src),
            site,
        },
        StoreIndexed {
            o,
            src,
            site,
            shape,
            region,
        } => StoreIndexed {
            region: n(region),
            o: n(o),
            src: n(src),
            site,
            shape,
        },
        AccessorKeyed { holder, f, setter } => AccessorKeyed {
            holder: n(holder),
            f: n(f),
            setter,
        },
        DefineAnyKey {
            o,
            key,
            value,
            get,
            set,
            at,
            accessor,
            annexb,
            by_value,
            desc,
        } => DefineAnyKey {
            o: n(o),
            key: n(key),
            value: n(value),
            get: n(get),
            set: n(set),
            at,
            accessor,
            annexb,
            by_value,
            desc: if desc == NO_NODE { NO_NODE } else { n(desc) },
        },
        Arith { dst, other } => Arith {
            dst: n(dst),
            other: if other == NO_NODE { NO_NODE } else { n(other) },
        },
        Range {
            op,
            other,
            dst,
            right,
        } => Range {
            op,
            other: if other == NO_NODE { NO_NODE } else { n(other) },
            dst: n(dst),
            right,
        },
        Plus {
            nested,
            key,
            str,
            num,
            other,
            right,
        } => Plus {
            nested,
            key,
            str: n(str),
            num: n(num),
            other: if other == NO_NODE { NO_NODE } else { n(other) },
            right,
        },
        ArrayLenArg { dst } => ArrayLenArg { dst: n(dst) },
        CaseMap { dst, upper } => CaseMap { dst: n(dst), upper },
        TextOp { dst, recv, arg, op } => TextOp {
            dst: n(dst),
            recv: n(recv),
            arg: if arg == NO_NODE { NO_NODE } else { n(arg) },
            op,
        },
        ConsoleFormat {
            reason,
            agg,
            region,
        } => ConsoleFormat {
            reason,
            agg: n(agg),
            region: n(region),
        },
        ShareBuffer { ta } => ShareBuffer { ta },
        ConvBufferWatch { ta, look } => ConvBufferWatch {
            ta,
            look: if look == NO_NODE { NO_NODE } else { n(look) },
        },
        Captures { rec, pat } => Captures { rec, pat },
        ObjTagProbe { t, key } => ObjTagProbe { t, key },
        StrReplace {
            dst,
            recv,
            search,
            repl,
        } => StrReplace {
            dst: n(dst),
            recv: n(recv),
            search: n(search),
            repl: n(repl),
        },
        StrSplit { dst, recv, sep } => StrSplit {
            dst: n(dst),
            recv: n(recv),
            sep: if sep == NO_NODE { NO_NODE } else { n(sep) },
        },
        StrIndex {
            dst,
            recv,
            search,
            last,
        } => StrIndex {
            dst: n(dst),
            recv: n(recv),
            search: n(search),
            last,
        },
        StrSubstring {
            dst,
            recv,
            start,
            end,
        } => StrSubstring {
            dst: n(dst),
            recv: n(recv),
            start: if start == NO_NODE { NO_NODE } else { n(start) },
            end: if end == NO_NODE { NO_NODE } else { n(end) },
        },
        StrAt { dst, recv, key } => StrAt {
            dst: n(dst),
            recv: n(recv),
            key: n(key),
        },
        ClassReplace { dst, tok, repl } => ClassReplace {
            dst: n(dst),
            tok,
            repl: n(repl),
        },
        RegExpPattern { tok } => RegExpPattern { tok },
        ViewedBuffer { view, fresh, share } => ViewedBuffer { view, fresh, share },
        BoundCall { reason, bound } => BoundCall { reason, bound },
        ThisTo { origin } => ThisTo { origin },
        CallArgs { call } => CallArgs { call: k(call) },
        RetInto { call, run } => RetInto { call: k(call), run },
        ArgInto { call, run, i } => ArgInto {
            call: k(call),
            run,
            i,
        },
        Spread { into, site } => Spread {
            into: n(into),
            site,
        },
        JsonCopy { dst, site, arr, at } => JsonCopy {
            dst: n(dst),
            site,
            arr,
            at,
        },
        SpreadFrom { src, site, from } => SpreadFrom {
            src,
            site,
            from: if from == NO_NODE { NO_NODE } else { n(from) },
        },
        OwnComputedKey { key, val, this } => OwnComputedKey {
            key: if key == NO_NODE { NO_NODE } else { n(key) },
            val: n(val),
            this: if this == NO_NODE { NO_NODE } else { n(this) },
        },
        OwnProtoKey { obj, val, this } => OwnProtoKey {
            obj,
            val: n(val),
            this: if this == NO_NODE { NO_NODE } else { n(this) },
        },
        ThisInst { call, ft } => ThisInst { call: k(call), ft },
        NativeThis { call, f } => NativeThis { call: k(call), f },
        WalkLive => WalkLive,
        BuiltinCallee => BuiltinCallee,
        ProxyCallee { p } => ProxyCallee { p },
        HolderStep { key, pass, stop } => HolderStep {
            key,
            pass: n(pass),
            stop: n(stop),
        },
        VisitHolders { origin, key, act } => VisitHolders {
            origin,
            key,
            act: act_map(act, &mut n, &mut k),
        },
        VisitStop { origin, key, act } => VisitStop {
            origin,
            key,
            act: act_map(act, &mut n, &mut k),
        },
    }
}

pub fn map_call(c: &CallSite, mut n: impl FnMut(NodeId) -> NodeId) -> CallSite {
    CallSite {
        arg_list: c.arg_list,
        ordered_spreads: c
            .ordered_spreads
            .iter()
            .map(|operand| crate::model::SpreadOperand {
                before: operand.before,
                source: n(operand.source),
                literal: operand
                    .literal
                    .as_ref()
                    .map(|values| values.iter().map(|&v| n(v)).collect()),
            })
            .collect(),
        first_arg_fixed: c.first_arg_fixed,
        spread_pos: c.spread_pos.map(|sp| crate::model::SpreadPosArgs {
            src: n(sp.src),
            joined: n(sp.joined),
            ..sp
        }),
        this: match c.this {
            ThisArg::Node(x) => ThisArg::Node(n(x)),
            ThisArg::Tok(t) => ThisArg::Tok(t),
            ThisArg::Undef => ThisArg::Undef,
        },
        args: c.args.iter().map(|&x| n(x)).collect(),
        spread: c.spread.iter().map(|&x| n(x)).collect(),
        ret: n(c.ret),
        site: c.site,
        region: n(c.region),
        fwd_of: None,
    }
}

/// Rename the object a literal's birth rule names: the rules generation
/// attaches to a constructor argument for the view it births (its
/// [[ViewedArrayBuffer]], `ViewedBuffer`: the view and the buffer it
/// allocates; a view of shared memory, `ShareBuffer`). A summary body names
/// the objects its literals birth by their template tokens; an instance's
/// copy of the rule acts on the objects the instance births there
/// (`fill_instance`), as the instance's slots hold them. Every other token
/// operand is the token a solver rule was applied to (a relay), which each
/// instance's own copy of that rule makes for its own token.
pub(super) fn map_cons_toks(c: &mut Cons, mut t: impl FnMut(Tok) -> Tok) {
    use Cons::*;
    match c {
        ShareBuffer { ta } => *ta = t(*ta),
        ViewedBuffer { view, fresh, .. } => {
            *view = t(*view);
            if let Some(f) = fresh {
                *f = t(*f);
            }
        }
        _ => {}
    }
}

/// The object token operands of a constraint (`map_cons_toks`).
pub(super) fn cons_toks(c: &Cons) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut x = *c;
    map_cons_toks(&mut x, |t| {
        out.push(t);
        t
    });
    out
}

pub(super) fn cons_fields(c: &Cons) -> (Vec<NodeId>, Vec<CallId>) {
    let mut ns = Vec::new();
    let mut ks = Vec::new();
    map_cons(
        c,
        |x| {
            ns.push(x);
            x
        },
        |k| {
            ks.push(k);
            k
        },
    );
    (ns, ks)
}

pub(super) fn call_nodes(c: &CallSite) -> Vec<NodeId> {
    let mut v = Vec::new();
    map_call(c, |x| {
        v.push(x);
        x
    });
    v
}

/// The constraint kinds generation attaches to program nodes: the summary
/// language. The solver's own relays are rebuilt by applying these.
pub(super) fn gen_kind(c: &Cons) -> bool {
    use Cons::*;
    matches!(
        c,
        Identity { .. }
            | HasProp { .. }
            | Load { .. }
            | ExportsLoad { .. }
            | ProtoKey { .. }
            | OwnValues { .. }
            | OwnKeys { .. }
            | OwnNames { .. }
            | OwnDescriptor { .. }
            | OwnDescs { .. }
            | ClassBindingGet { .. }
            | ClassBindingSet { .. }
            | CjsPublish { .. }
            | Spread { .. }
            | JsonCopy { .. }
            | Store { .. }
            | Call { .. }
            | New { .. }
            | NewProgram { .. }
            | FromArrayLike { .. }
            | ReflectNew { .. }
            | NewNamed { .. }
            | SuperCtor { .. }
            | MCall { .. }
            | TopSink { .. }
            | Raise { .. }
            | RuntimeStore { .. }
            | HandOver { .. }
            | ContractThis { .. }
            | OverrideThis { .. }
            | TopIfAny { .. }
            | RequireSpec { .. }
            | ImportSpec { .. }
            | TopIfTop { .. }
            | Guard { .. }
            | NotNullish { .. }
            | FieldTruthy { .. }
            | Fulfil { .. }
            | IterSelf { .. }
            | Falsy { .. }
            | NotBuffer { .. }
            | CallableValues { .. }
            | StackOverride { .. }
            | NotObjectProto { .. }
            | NotInstance { .. }
            | MemberOf { .. }
            | NotRegExp { .. }
            | ProtoObjects { .. }
            | NotNull { .. }
            | RecordEntry { .. }
            | ArrayRecordEntry { .. }
            | SpreadOther { .. }
            | SpreadPosSrc { .. }
            | EventsPart { .. }
            | SpreadForeign { .. }
            | RestSpread { .. }
            | TypeIs { .. }
            | Objects { .. }
            | TypeofObject { .. }
            | PrimEqual { .. }
            | IntegerEqual { .. }
            | PrimNoneOf { .. }
            | TypeofValue { .. }
            | Brand { .. }
            | NotUndefined { .. }
            | Hard { .. }
            | Miss { .. }
            | DeleteKey { .. }
            // Rule PXINV: what a Proxy receiver does under a computed key
            // (`delete o[k]`, `Object.hasOwn(o, k)`) and the tests an
            // invariant check runs are program rules too: a run's copy acts
            // on the run's receiver and key.
            | DeleteIdx { .. }
            | OwnProp { .. }
            | Meta { .. }
            | DefineKey { .. }
            | DefineAll { .. }
            | AddsKeys
            | Implicit { .. }
            | HasInstance { .. }
            | IdxLoad { .. }
            | EnumChain { .. }
            | EnumLoad { .. }
            | MapEntryAt { .. }
            | ForInAcc { .. }
            | DescriptorKey { .. }
            | ForInMeet { .. }
            | IdxKey { .. }
            | IdxOwnLoad { .. }
            | IdxOwnKey { .. }
            | OwnGate { .. }
            | OwnTest { .. }
            | IdxMCall { .. }
            | IdxKeyCall { .. }
            | ForInBody { .. }
            | DefineKeyed { .. }
            | DeleteKeyed { .. }
            | StoreKeyed { .. }
            | StoreIndexed { .. }
            | AccessorKeyed { .. }
            | DefineAnyKey { .. }
            | OwnComputedKey { .. }
            | Arith { .. }
            | Range { .. }
            | LenIndex { .. }
            | RestLen { .. }
            | Plus { .. }
            | ArrayLenArg { .. }
            | CaseMap { .. }
            | TextOp { .. }
            | IterNext { .. }
            | ProtoOf { .. }
            | ThisFrom { .. }
            | SuperFrom { .. }
            | ReflectRecv { .. }
            | BirthField { .. }
            | CreateProto { .. }
            | NewTargetHard { .. }
            | NativeParent { .. }
            | ShareBuffer { .. }
            | ConvBufferWatch { .. }
            | Captures { .. }
            | ObjTagProbe { .. }
            | StrReplace { .. }
            | StrSplit { .. }
            | StrIndex { .. }
            | StrSubstring { .. }
            | StrAt { .. }
            | ClassReplace { .. }
            | RegExpPattern { .. }
            | ViewedBuffer { .. }
            | BoundCall { .. }
            | CaptureStack { .. }
            | AnnexBDefine { .. }
            | AnnexBLookup { .. }
            | Accessor { .. }
            | ProtoFrom { .. }
    )
}

/// Read rules: their only output is `dst`; per-token effects (getters,
/// protocols) are the same for every call. (`Plus` has two outputs and is
/// none here: it is never dropped as a dead read.)
pub(super) fn read_dst(c: &Cons) -> Option<NodeId> {
    use Cons::*;
    match *c {
        Load { dst, .. }
        | ExportsLoad { dst, .. }
        | ProtoKey { dst, .. }
        | OwnValues { dst, .. }
        | OwnKeys { dst }
        | OwnNames { dst }
        | ClassBindingGet { dst }
        | CjsPublish { dst }
        | IdxLoad { dst, .. }
        | EnumChain { dst, .. }
        | EnumLoad { dst, .. }
        | MapEntryAt { dst, .. }
        | IdxKey { dst, .. }
        | ElemUndef { dst, .. }
        | IdxOwnLoad { dst, .. }
        | IdxOwnKey { dst, .. }
        | OwnTest { dst, .. }
        | Arith { dst, .. }
        | Range { dst, .. }
        | ArrayLenArg { dst }
        | CaseMap { dst, .. }
        | TextOp { dst, .. }
        | StrReplace { dst, .. }
        | StrSplit { dst, .. }
        | StrIndex { dst, .. }
        | StrSubstring { dst, .. }
        | StrAt { dst, .. }
        | ClassReplace { dst, .. }
        | IterNext { dst }
        | FromArrayLike { dst }
        | ProtoOf { dst }
        | ProtoValues { dst } => Some(dst),
        _ => None,
    }
}
