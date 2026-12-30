A private field is looked up per object: on an object or a class that a constructor returned, each keeps its own fields, and `#x in o`, reads and writes follow that object.
