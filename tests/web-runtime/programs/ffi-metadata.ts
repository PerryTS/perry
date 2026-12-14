// The compiler answers this itself, whatever the declaration lists.
declare function getBundleId(value?: any): string;
console.log(typeof getBundleId(console.log("metadata argument")));
