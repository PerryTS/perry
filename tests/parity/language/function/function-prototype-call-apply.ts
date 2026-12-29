// %Function.prototype% is a function: call and apply run it, and it returns undefined.
const proto: any = Function.prototype;
const show = (name: string, run: () => any) => {
  try { console.log(name, run()); } catch (e: any) { console.log(name, e.name); }
};
show("call", () => proto.call({}));
show("call without arguments", () => proto.call());
show("call with arguments", () => proto.call(1, 2, 3));
show("apply", () => proto.apply({}, [1]));
show("apply without arguments", () => proto.apply());
show("apply with a list that is none", () => proto.apply({}, 5));
show("call of call", () => Function.prototype.call.call(proto, {}));
show("apply of call", () => Function.prototype.call.apply(proto, [{}] as any));
show("bind", () => proto.bind({}, 1)());
show("Reflect.apply", () => Reflect.apply(proto, {}, []));
show("an object has no call", () => (Function.prototype.call as any).call({}));
show("nor apply", () => (Function.prototype.apply as any).call(Object.create(proto), {}));
show("another prototype", () => (Object.prototype as any).call({}));
