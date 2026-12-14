import { gc, getAppVersion } from "./ffi-metadata-lib";
// The compiler answers this itself, whatever the declaration lists.
declare function getBundleId(value?: any): string;
console.log(typeof getBundleId(console.log("metadata argument")));
console.log(getAppVersion(42));
console.log(gc("ran"));
