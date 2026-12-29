// The message of a refused built-in call names the class of its receiver,
// for the prototype object of a class as well.
class Point { x = 1; }
class Point3 extends Point { z = 3; }
for (const receiver of [Point.prototype, Point3.prototype, new Point3()] as any[]) {
  try {
    Map.prototype.get.call(receiver, 1);
  } catch (error: any) {
    console.log(error.name, error.message);
  }
}
