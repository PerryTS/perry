function check(value: boolean, label: string) {
  if (!value) {
    throw label;
  }
}

let computedOrder = "";
const computedReceiver: any = {};
const computedKeyObject: any = {
  toString: function() {
    computedOrder += "key-tostring,";
    return "slot";
  }
};
function computedBase(): any {
  computedOrder += "base,";
  return computedReceiver;
}
function computedKeyValue(): any {
  computedOrder += "key,";
  return computedKeyObject;
}
function computedRhs(): any {
  computedOrder += "rhs,";
  return 99;
}
const computedResult = computedBase()[computedKeyValue()] = computedRhs();
check(computedResult === 99, "computed assignment expression result");
check(computedReceiver.slot === 99, "computed assignment stored value");
check(
  computedOrder === "base,key,rhs,key-tostring,",
  "computed assignment order: " + computedOrder
);

let arrayOrder = "";
const arrayIterable: any = {};
arrayIterable[Symbol.iterator] = function() {
  arrayOrder += "iterator,";
  return {
    next: function() {
      arrayOrder += "next,";
      return { done: false, value: 42 };
    },
    return: function() {
      arrayOrder += "return,";
      return { done: true };
    }
  };
};
const arrayTargetObject: any = {};
const arrayTargetKey: any = {
  toString: function() {
    arrayOrder += "target-key-tostring,";
    return "slot";
  }
};
function arraySource(): any {
  arrayOrder += "source,";
  return arrayIterable;
}
function arrayTarget(): any {
  arrayOrder += "target,";
  return arrayTargetObject;
}
function arrayKey(): any {
  arrayOrder += "target-key,";
  return arrayTargetKey;
}
[arrayTarget()[arrayKey()]] = arraySource();
check(arrayTargetObject.slot === 42, "array destructuring member target value");
check(
  arrayOrder === "source,iterator,target,target-key,next,target-key-tostring,return,",
  "array destructuring member target order: " + arrayOrder
);

let setterOrder = "";
let setterThis: any = null;
let setterValue: any = null;
const setterProto: any = {};
Object.defineProperty(setterProto, "slot", {
  set: function(v: any) {
    setterOrder += "setter,";
    setterThis = this;
    setterValue = v;
    this.recorded = v;
  }
});
const setterReceiver: any = Object.create(setterProto);
const setterKey: any = {
  toString: function() {
    setterOrder += "target-key-tostring,";
    return "slot";
  }
};
function setterTarget(): any {
  setterOrder += "target,";
  return setterReceiver;
}
function setterTargetKey(): any {
  setterOrder += "target-key,";
  return setterKey;
}
({ prop: setterTarget()[setterTargetKey()] } = { prop: 11 });
check(setterThis === setterReceiver, "object destructuring inherited setter receiver");
check(setterValue === 11, "object destructuring inherited setter argument");
check(setterReceiver.recorded === 11, "object destructuring inherited setter effect");
check(
  setterOrder === "target,target-key,target-key-tostring,setter,",
  "object destructuring inherited setter order: " + setterOrder
);

console.log("assignment evaluation order ok");
