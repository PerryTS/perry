// A static getter: the read runs no other body, so the entry that reports is
// the getter itself. (With an instance getter the arm also takes the
// constructor of `new A()` for inactive, and that body reports first.)
class A { static get x() { console.log("BODY:accessor"); return 1; } }
console.log(A.x);
