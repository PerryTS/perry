// GetIterator must obtain @@iterator before reading next. A bare iterator
// is valid as the result of that method, but cannot stand in for it.
function next() {
    console.log("unexpected next");
    return { done: true };
}

function* delegate(obj: any) {
    yield* obj;
}

function check(label: string, obj: any) {
    try {
        for (const x of obj) console.log(x);
        console.log("unexpected loop completion");
    } catch (e: any) {
        console.log(label, "for-of", e instanceof TypeError, e.message.includes("is not iterable"));
    }
    try {
        delegate(obj).next();
        console.log("unexpected delegation");
    } catch (e: any) {
        console.log(label, "yield*", e instanceof TypeError, e.message.includes("is not iterable"));
    }
    try {
        const [a] = obj;
        console.log("unexpected binding", a);
    } catch (e: any) {
        console.log(label, "binding", e instanceof TypeError, e.message.includes("is not iterable"));
    }
    try {
        console.log("unexpected spread", [...obj]);
    } catch (e: any) {
        console.log(label, "spread", e instanceof TypeError, e.message.includes("is not iterable"));
    }
}

check("missing", { next });
check("undefined", { next, [Symbol.iterator]: undefined });
check("null", { next, [Symbol.iterator]: null });
check("non-callable", { next, [Symbol.iterator]: 42 });
check("getter", {
    next,
    get [Symbol.iterator]() {
        console.log("get iterator");
        return undefined;
    },
});
