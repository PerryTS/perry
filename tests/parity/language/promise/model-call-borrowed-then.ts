// Both cleanup paths invoke onFinally with no actuals.
// The receiver's own then is called with two handlers.
const receiver = {then(ok: any, fail: any) {
    console.log("handlers", arguments.length, typeof ok, typeof fail);
}};
Promise.prototype.catch.call(receiver, () => {});
Promise.prototype.finally.call(receiver, () => {});
