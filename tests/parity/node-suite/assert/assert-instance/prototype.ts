import assert from "node:assert";

// An instance of assert.Assert inherits from Assert.prototype.
const Assert: any = (assert as any).Assert;
for (const options of [undefined, { strict: false }, { skipPrototype: true }]) {
  const instance: any = new Assert(options);
  console.log("getPrototypeOf:", Object.getPrototypeOf(instance) === Assert.prototype);
  console.log("instanceof:", instance instanceof Assert);
  console.log("isPrototypeOf:", Assert.prototype.isPrototypeOf(instance));
}
