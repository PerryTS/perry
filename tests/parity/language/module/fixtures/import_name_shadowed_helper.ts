export class Dep {
  kind = "import";
  static tag() {
    return "import-static";
  }
}
export function depFn() {
  return "import-fn";
}
