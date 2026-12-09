//! Shared class ids for externally implemented payload families.
pub const GZIP: u32 = 0xFFFF_241D;
pub const GUNZIP: u32 = 0xFFFF_241E;
pub const DEFLATE: u32 = 0xFFFF_241F;
pub const INFLATE: u32 = 0xFFFF_2420;
pub const DEFLATE_RAW: u32 = 0xFFFF_2421;
pub const INFLATE_RAW: u32 = 0xFFFF_2422;
pub const UNZIP: u32 = 0xFFFF_2423;
pub const BROTLI_COMPRESS: u32 = 0xFFFF_2424;
pub const BROTLI_DECOMPRESS: u32 = 0xFFFF_2425;
pub const ZSTD_COMPRESS: u32 = 0xFFFF_2426;
pub const ZSTD_DECOMPRESS: u32 = 0xFFFF_2427;
pub const ZLIB_BASE: u32 = 0xFFFF_2428;
pub const HTTP_SERVER_RESPONSE: u32 = 0xFFFF_2429;
pub const NET_BLOCK_LIST: u32 = 0xFFFF_242A;
pub const NET_SOCKET_ADDRESS: u32 = 0xFFFF_242B;
pub const NET_SOCKET: u32 = 0xFFFF_242C;
pub const NET_SERVER: u32 = 0xFFFF_242D;
pub const HTTP_PARSER: u32 = 0xFFFF_242E;
pub const WS_CODEC: u32 = 0xFFFF_242F;
pub const HTTP2_CODEC: u32 = 0xFFFF_2430;
pub const HTTP_CLIENT_PARSER: u32 = 0xFFFF_2431;
/// node:http's server-side `IncomingMessage`: an ordinary Readable carrying
/// the parsed request as its payload (HTTP/1 server requests).
pub const HTTP_SERVER_INCOMING_MESSAGE: u32 = 0xFFFF_2437;
/// Native scalar state of the private child of a node:http.Server.
pub const HTTP_SERVER_STATE: u32 = 0xFFFF_243F;
