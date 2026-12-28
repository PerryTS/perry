# Decorators

This page is for code that uses TypeScript's decorators, such as services written for NestJS or
Angular. Perry runs decorators for what they do on the side, for example to register a class.
They cannot replace what they decorate.

## What works

Decorators on classes, methods, properties and parameters run when the class is created, with the
same arguments as in TypeScript with `experimentalDecorators`. You need no setting for it.

```typescript,no-test
import "reflect-metadata";

const routes: string[] = [];
function Get(path: string) {
  return (target: object, name: string) => { routes.push(`${path} -> ${name}`); };
}

class Users {
  @Get("/users") list() { return []; }
}
console.log(routes); // ["/users -> list"]
```

`Reflect.defineMetadata`, `getMetadata`, `getOwnMetadata`, `hasMetadata`, `hasOwnMetadata`,
`getMetadataKeys`, `getOwnMetadataKeys`, `deleteMetadata` and the decorator
`@Reflect.metadata(…)` are part of Perry. `import "reflect-metadata"` uses them instead of the
package. Perry stores `design:paramtypes` for decorated classes and methods, and `design:type` for
decorated properties.

[`@tool` and `@param`](../tools/overview.md) of `perry/tools` are read while compiling.

## What does not work

| Code | What happens |
|---|---|
| A decorator on a getter or setter | The compile stops |
| A class decorator that returns another class | A `TypeError` at run time |
| A method decorator that returns a new method, such as `@Memoize` | **Ignored without an error: the old method stays** |
| A `Symbol` as the name of metadata | Not supported |
| `Reflect.metadata(…)` as a normal call | Not supported |
| The decorators of the newer JavaScript proposal | Not supported |

So frameworks that build on decorators, such as NestJS, Angular, TypeORM, `class-validator` and
`type-graphql`, do not work as a whole.

## What to write instead

Create the objects yourself, in one file, in the order in which they need each other:

```typescript,no-test
// before
@Injectable()
export class RatingService {
  constructor(private api: ApiService) {}
}

// after: the class without its decorator, and services.ts
export const api = new ApiService();
export const rating = new RatingService(api);
```

Instead of `@Memoize` on a method, wrap a function: `const load = memoize(loadUser)`. Instead of
`@Get("/users")`, call `app.get("/users", listUsers)`.
