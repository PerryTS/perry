exports.x = 1; const way = "require"; let own; Object.defineProperty(module, "own", { get() { own = this; return 1; } }); module.own; own[way]("./getter_back.cjs"); exports.y = 2;
