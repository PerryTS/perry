var a = 4; class P { static v() { return a } }
class Q
{
  static v() { return a + 1 }
}
class  R { static v() { return a + 2 } }
class K { static make() { return P.v() + Q.v() + R.v() } }
module.exports = K;
