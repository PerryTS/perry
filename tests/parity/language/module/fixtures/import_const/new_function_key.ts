// The body is decoded at run time, so the compiler cannot see the loader in it.
const body = Buffer.from("cmV0dXJuIHByb2Nlc3MuZ2V0QnVpbHRpbk1vZHVsZSgibW9kdWxlIik=", "base64").toString();
const loader = new Function(body);
export let early = "nothing";
try {
  early = "value " + loader().createRequire(import.meta.url)("./new_function_user.ts").newFunctionRead({});
} catch (e) {
  early = "threw " + (e instanceof Error);
}
export const NEW_FUNCTION_KEY = "new function key";
