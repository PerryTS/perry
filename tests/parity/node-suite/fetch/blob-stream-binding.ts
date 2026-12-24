const g = globalThis as any;
const original = g.Blob;
const nativeStream = original.prototype.stream;
const existing = new Blob(["abc"]);
console.log("native", new Blob([]).stream() instanceof ReadableStream);
console.log("method", existing.stream === nativeStream);
g.Blob.prototype.stream = function () { return { patched: this.size }; };
console.log("patched", JSON.stringify(new Blob(["a"]).stream()));
console.log("existing", JSON.stringify(existing.stream()));
console.log("saved", nativeStream.call(existing) instanceof ReadableStream);

class MyBlob {
  stream() { return { mine: true }; }
}
g.Blob = MyBlob;
console.log("captured", new original(["a"]).stream() instanceof ReadableStream);
console.log("swapped", JSON.stringify(new Blob([]).stream()));
const replacement = new globalThis.Blob([]);
console.log("local", JSON.stringify(replacement.stream()));
console.log("prior", JSON.stringify(existing.stream()));
