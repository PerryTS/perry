// `a[ i ] = f( a[ i ] )` over a rest array: each position keeps its own
// values, also when the callee, an alias or a later pass writes the array.
class Nd { isNode = true; }
class ConstN extends Nd { value: any; constructor( v: any ) { super(); this.value = v; } }
class VarN extends Nd { node: any; name: any; readOnly: any; constructor( node: any, name: any = null, readOnly: any = false ) { super(); this.node = node; this.name = name; this.readOnly = readOnly; } }
class PropN extends Nd { nodeType: any; name: any; constructor( nodeType: any, name: any = null ) { super(); this.nodeType = nodeType; this.name = name; } }
const mapArray: any = function ( array: any, alt: any = null ) { const len = array.length; for ( let i = 0; i < len; i ++ ) { array[ i ] = nodeObject( array[ i ], alt ); } return array; };
const nodeArray = ( v: any ) => new mapArray( v );
const proxyOf: any = function ( NodeClass: any ) { return ( ...params: any[] ) => new NodeClass( ...nodeArray( params ) ); };
const nodeObject = ( val: any, alt: any = null ) => typeof val === 'number' ? new ConstN( val ) : val;
const createVar = proxyOf( VarN );
const property = proxyOf( PropN );
const v = createVar( new ConstN( 1 ), 'myVar' );
const p = property( 'vec3', 'DiffuseColor' );
const w = createVar( 7, 'other', true );
const d: any = {};
d[ 'VERTEX_' + v.name ] = 1; d[ 'VERTEX_' + p.name ] = 2; d[ 'T_' + p.nodeType ] = 3;
console.log( Object.keys( d ).join(), 'N_' + w.name, w.node.value, w.readOnly, v.node.value );

// The callee writes another index of the same array.
let held: any = null;
const shove = ( val: any ) => { held[ held.length - 1 ] = val; return val; };
function shoved( ...xs: any[] ) { held = xs; for ( let i = 0; i < 1; i ++ ) { xs[ i ] = shove( xs[ i ] ); } return xs; }
console.log( shoved( 'a', 'b', 'c' ).join() );

// An early break leaves the later positions as they were.
function firstOnly( ...xs: any[] ) { for ( let i = 0; i < xs.length; i ++ ) { if ( i > 0 ) break; xs[ i ] = nodeObject( xs[ i ] ); } return xs; }
const f = firstOnly( 1, 2, 'k' );
console.log( f[ 0 ].value, f[ 1 ], f[ 2 ], typeof f[ 1 ] );

// The array grows and is sorted while it is mapped.
function grown( ...xs: any[] ) { const n = xs.length; for ( let i = 0; i < n; i ++ ) { xs[ i ] = String( xs[ i ] ) + i; xs.push( xs[ i ] ); } xs.sort(); for ( let i = 0; i < xs.length; i ++ ) { xs[ i ] = nodeObject( xs[ i ] ); } return xs; }
console.log( grown( 'q', 3, 'b' ).join() );

// The key of the result decides a member name.
const names = ( ...xs: any[] ) => { for ( let i = 0; i < xs.length; i ++ ) { xs[ i ] = nodeObject( xs[ i ] ); } return xs; };
const o: any = { alpha: 1, beta: 2 };
const ns = names( 'alpha', 5, 'beta' );
console.log( o[ ns[ 0 ] ], ns[ 1 ].value, o[ ns[ 2 ] ], ns[ 1 ] instanceof ConstN );
