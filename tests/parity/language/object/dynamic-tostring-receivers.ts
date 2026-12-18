function invoke(receiver: any) {
  try {
    const value = receiver.toString();
    console.log(typeof value, value);
  } catch (error) {
    console.log(error instanceof TypeError);
  }
}

invoke(Symbol("sym"));
class Detached {}
Object.setPrototypeOf(Detached, null);
invoke(Detached);
class Custom {}
Object.setPrototypeOf(Custom, { toString() { return 61; } });
invoke(Custom);
class NonCallable {}
Object.setPrototypeOf(NonCallable, { toString: 1 });
invoke(NonCallable);
