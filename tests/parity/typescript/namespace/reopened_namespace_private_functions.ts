// Each block of a reopened namespace has functions of its own.
namespace N {
  function h() { return 1; }
  export const a = () => h();
}
namespace N {
  function h() { return 2; }
  export const b = () => h();
}
namespace N {
  export function k() { return 3; }
  export const c = () => k();
}
console.log(N.a(), N.b(), N.k(), N.c());
