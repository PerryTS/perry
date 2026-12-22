const proxy: any = new Proxy({}, {
  get(_, k) {
    if (k === Symbol.asyncDispose) return "async";
    if (k === Symbol.dispose) return "sync";
    return "other";
  },
});
console.log(proxy[Symbol.asyncDispose], proxy[Symbol.dispose], proxy["asyncDispose"]);
