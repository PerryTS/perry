import { TAG, tagged } from "./fixtures/symbols.ts";
const other = Symbol("tag");
console.log(TAG === other, typeof TAG, TAG.toString(), (tagged as any)[TAG], (tagged as any)[other]);
console.log(Object.getOwnPropertySymbols(tagged).length, Object.keys(tagged).join(","));
