// Keep the global untouched so a constructor proof cannot mask a bad method call.
const existing = new Blob(["abc"]);
Blob.prototype.stream = function () { return { patched: this.size }; } as any;
console.log("existing", JSON.stringify(existing.stream()));
console.log("inline", JSON.stringify(new Blob(["12"]).stream()));
const file = new File(["f"], "file");
console.log("inherited", JSON.stringify(file.stream()));
const other = new Blob(["o"]);
other.stream = function () { return { own: true }; } as any;
console.log("own", JSON.stringify(other.stream()));
