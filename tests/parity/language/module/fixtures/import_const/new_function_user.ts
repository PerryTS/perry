import { NEW_FUNCTION_KEY } from "./new_function_key.ts";
console.log("new_function_user.ts runs", NEW_FUNCTION_KEY);
export function newFunctionRead(o: any): any { return NEW_FUNCTION_KEY + o[NEW_FUNCTION_KEY]; }
