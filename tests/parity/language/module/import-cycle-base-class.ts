// The base class lives in the module that calls the factory before it starts:
// its dead zone throws, and a derived instance is complete right after it.
import "./fixtures/import_cycle/base_child.ts";
import { Base } from "./fixtures/import_cycle/base_parent.ts";
import { local } from "./fixtures/import_cycle/base_child.ts";
console.log(JSON.stringify(new (local(Base))(3)), new (local(Base))(3).hi());
