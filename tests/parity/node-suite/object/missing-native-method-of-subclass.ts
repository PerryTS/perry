// A method that a program's subclass of a native class does not have throws.
class MyBlob extends Blob {
  mine() {
    return `mine ${this.size}`;
  }
}
class MyFile extends File {}
class MyForm extends FormData {}

function report(label: string, call: () => unknown) {
  try {
    console.log(label, call());
  } catch (e: any) {
    console.log(label, e.name, e.message);
  }
}

const blob: any = new MyBlob(["abc"]);
const file: any = new MyFile(["ab"], "name.txt");
const form: any = new MyForm();
form.append("key", "value");

report("blob", () => blob.nope());
report("file", () => file.append("a", "b"));
report("form", () => form.text());
for (const [label, object, name] of [
  ["blob", blob, "get"],
  ["file", file, "nope"],
  ["form", form, "arrayBuffer"],
] as [string, any, string][]) {
  report(`${label}[${name}]`, () => object[name]());
}
report("optional", () => blob.nope?.());

// The methods that are there still run.
report("own", () => blob.mine());
report("inherited", () => blob.slice(1).size);
report("form get", () => form.get("key"));
report("form delete", () => form.delete("key"));
report("Object.prototype", () => file.hasOwnProperty("nope"));
report("toString", () => form.toString());
(Blob.prototype as any).late = function () {
  return `late ${this.size}`;
};
report("added to Blob", () => blob.late());
report("added, computed", () => file["la" + "te"]());
blob.nope = () => "assigned";
report("assigned", () => blob.nope());
blob.text().then((text: string) => console.log("text", text));
