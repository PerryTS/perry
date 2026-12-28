// Each call creates its own rest array / arguments object (ECMA-262 10.2.11
// steps 22 and 26): closures of one function literal, called on the same
// receiver, never see each other's arguments.
class Nd { kept: any; isNode = true; }
class ConstN extends Nd { value: any; constructor( v: any ) { super(); this.value = v; } }
class ConvN extends Nd { node: any; convertTo: any; constructor( node: any, t: any ) { super(); this.node = node; this.convertTo = t; } }
class OpN extends Nd { a: any; b: any; constructor( a: any, b: any ) { super(); this.a = a; this.b = b; } }
class VarN extends Nd { node: any; name: any; constructor( node: any, name: any = null ) { super(); this.node = node; this.name = name; } }
const nodeObject = ( val: any ) => typeof val === 'number' ? new ConstN( val ) : val;
const convert = ( node: any, types: any ) => new ConvN( nodeObject( node ), types );
const mul = ( a: any, b: any ) => new OpN( nodeObject( a ), nodeObject( b ) );
const createVar = ( node: any, name: any = null ) => new VarN( node, name );
function mk( el: any ) { return function ( this: any, ...params: any[] ) { return el( this, ...params ); }; }
function mkArgs( el: any ) { return function ( this: any ) { return el( this, arguments[ 0 ] ); }; }
function mkLeak( el: any ) { return function ( this: any, ...params: any[] ) { this.kept = params; return () => el( this, ...params ); }; }
function mkRec( el: any ) { const f: any = function ( this: any, ...params: any[] ) { if ( params.length > 1 ) return f.call( this, params[ 1 ] ); return el( this, ...params ); }; return f; }
const P: any = Nd.prototype;
P.convert = mk( convert ); P.mul = mk( mul ); P.toVar = mk( createVar );
P.convertA = mkArgs( convert ); P.mulA = mkArgs( mul );
P.convertL = mkLeak( convert ); P.mulL = mkLeak( mul );
P.convertR = mkRec( convert ); P.mulR = mkRec( mul );
const c: any = new ConstN( 1 );
const d: any = {};
function key( prefix: string, v: any ) { const k = prefix + v; d[ k ] = ( d[ k ] || 0 ) + 1; return k; }
// rest arrays
const x = c.mul( 2.0 ), y = c.convert( 'vec3' ), v = x.toVar( 'myVar' );
console.log( key( 'T_', y.convertTo ), key( 'N_', v.name ), x.b.value, d.T_vec3, d.N_myVar );
// arguments objects
const xa = c.mulA( 4.0 ), ya = c.convertA( 'vec2' );
console.log( key( 'T_', ya.convertTo ), xa.b.value, d.T_vec2 );
// a leaked rest array: reads see its own closure's arguments, a store reaches that closure
const lazyMul = c.mulL( 5.0 ), lazyConv = c.convertL( 'mat3' );
console.log( c.kept.length, c.kept[ 0 ] );
c.kept[ 0 ] = 'mat4';
console.log( key( 'T_', lazyConv().convertTo ), lazyMul().b.value, d.T_mat4, d.T_mat3 );
// the same closure twice, and through itself
const y1 = c.convert( 'float' ), y2 = c.convert( 'int' );
console.log( key( 'T_', y1.convertTo ), key( 'T_', y2.convertTo ), c.convertR( 'a', 'bool' ).convertTo, c.mulR( 6.0, 7.0 ).b.value );
// bound, call, apply, Reflect.apply
const bc = mk( convert ).bind( c ), bm = mk( mul ).bind( c );
console.log( bc( 'uint' ).convertTo, bm( 8.0 ).b.value, P.convert.call( c, 'vec4' ).convertTo, P.mul.apply( c, [ 9.0 ] ).b.value, Reflect.apply( P.toVar, c, [ 'n2' ] ).name );
// a rest method two classes inherit
class Base { held: any; m( ...p: any[] ) { this.held = p; return this; } }
class Q1 extends Base {} class Q2 extends Base {}
const q1 = new Q1().m( 'one' ), q2 = new Q2().m( 2, 3 );
console.log( q1.held.length, q1.held[ 0 ], q2.held.length, q2.held[ 0 ] + q2.held[ 1 ] );
console.log( Object.keys( d ).sort().join( ' ' ) );
