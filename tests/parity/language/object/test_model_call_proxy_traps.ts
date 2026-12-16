for (const trap of ["getPrototypeOf","setPrototypeOf","isExtensible","preventExtensions",
                    "getOwnPropertyDescriptor","defineProperty","has","get","set",
                    "deleteProperty","ownKeys","apply","construct"]) {
    const target = function() {};
    const handler = {[trap](...args) {
        const last = args[args.length - 1];
        console.log(trap, this === handler, args.length, args[0] === target,
            args[1] === "key", last === proxy);
        return Reflect[trap](...args);
    }};
    const proxy = new Proxy(target, handler);
    const operations = {
        setPrototypeOf: [null], getOwnPropertyDescriptor: ["key"],
        defineProperty: ["key", {value: 1}], has: ["key"], get: ["key"],
        set: ["key", 1], deleteProperty: ["key"], apply: [null, [1]], construct: [[2]]
    };
    Reflect[trap](proxy, ...(operations[trap] || []));
}
function callback(x, y, z) { console.log("forward", arguments.length, x, y, z); }
const forward = new Proxy(callback, {});
forward(1, 2);
new forward(3, 4);
