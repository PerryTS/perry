# Supported API Reference

This page is auto-generated from Perry's compile-time API manifest (`perry-api-manifest::API_MANIFEST`). It is the source of truth for what `perry compile` accepts; references to symbols not listed here produce `R005 UnimplementedApi` (issue #463). Stubs (#464) are flagged ⚠ — they link cleanly but no-op at runtime on the chosen target.

Total: 2980 entries across 108 modules.

## Modules

- [`@lydell/node-pty`](#lydellnode-pty)
- [`@parcel/watcher`](#parcelwatcher)
- [`@parcel/watcher-darwin-arm64`](#parcelwatcher-darwin-arm64)
- [`@parcel/watcher-darwin-x64`](#parcelwatcher-darwin-x64)
- [`@parcel/watcher-linux-arm64-glibc`](#parcelwatcher-linux-arm64-glibc)
- [`@parcel/watcher-linux-arm64-musl`](#parcelwatcher-linux-arm64-musl)
- [`@parcel/watcher-linux-x64-glibc`](#parcelwatcher-linux-x64-glibc)
- [`@parcel/watcher-linux-x64-musl`](#parcelwatcher-linux-x64-musl)
- [`@parcel/watcher-win32-arm64`](#parcelwatcher-win32-arm64)
- [`@parcel/watcher-win32-x64`](#parcelwatcher-win32-x64)
- [`@perryts/pdf`](#perrytspdf)
- [`__disposable__`](#__disposable__)
- [`__websocket__`](#__websocket__)
- [`argon2`](#argon2)
- [`assert`](#assert)
- [`assert/strict`](#assertstrict)
- [`async_hooks`](#async_hooks)
- [`bcrypt`](#bcrypt)
- [`better-sqlite3`](#better-sqlite3)
- [`buffer`](#buffer)
- [`bun`](#bun)
- [`bun-pty`](#bun-pty)
- [`bun:ffi`](#bunffi)
- [`bun:jsc`](#bunjsc)
- [`bun:sqlite`](#bunsqlite)
- [`child_process`](#child_process)
- [`cluster`](#cluster)
- [`console`](#console)
- [`constants`](#constants)
- [`crypto`](#crypto)
- [`dgram`](#dgram)
- [`diagnostics_channel`](#diagnostics_channel)
- [`dns`](#dns)
- [`dns/promises`](#dnspromises)
- [`domain`](#domain)
- [`events`](#events)
- [`fetch`](#fetch)
- [`ffi`](#ffi)
- [`fs`](#fs)
- [`fs/promises`](#fspromises)
- [`http`](#http)
- [`http2`](#http2)
- [`https`](#https)
- [`inspector`](#inspector)
- [`inspector/promises`](#inspectorpromises)
- [`module`](#module)
- [`net`](#net)
- [`node-fetch`](#node-fetch)
- [`node-pty`](#node-pty)
- [`os`](#os)
- [`path`](#path)
- [`path/posix`](#pathposix)
- [`path/win32`](#pathwin32)
- [`perf_hooks`](#perf_hooks)
- [`perry`](#perry)
- [`perry/ads`](#perryads)
- [`perry/audio`](#perryaudio)
- [`perry/background`](#perrybackground)
- [`perry/component`](#perrycomponent)
- [`perry/compose`](#perrycompose)
- [`perry/container`](#perrycontainer)
- [`perry/container-compose`](#perrycontainer-compose)
- [`perry/gc`](#perrygc)
- [`perry/i18n`](#perryi18n)
- [`perry/ios`](#perryios)
- [`perry/media`](#perrymedia)
- [`perry/native`](#perrynative)
- [`perry/plugin`](#perryplugin)
- [`perry/system`](#perrysystem)
- [`perry/thread`](#perrythread)
- [`perry/tools`](#perrytools)
- [`perry/tui`](#perrytui)
- [`perry/ui`](#perryui)
- [`perry/updater`](#perryupdater)
- [`perry/widget`](#perrywidget)
- [`perry/workloads`](#perryworkloads)
- [`perry/yoga`](#perryyoga)
- [`process`](#process)
- [`punycode`](#punycode)
- [`querystring`](#querystring)
- [`readline`](#readline)
- [`readline/promises`](#readlinepromises)
- [`repl`](#repl)
- [`sea`](#sea)
- [`sharp`](#sharp)
- [`sqlite`](#sqlite)
- [`stream`](#stream)
- [`stream/consumers`](#streamconsumers)
- [`stream/promises`](#streampromises)
- [`stream/web`](#streamweb)
- [`streams`](#streams)
- [`string_decoder`](#string_decoder)
- [`sys`](#sys)
- [`test`](#test)
- [`test/reporters`](#testreporters)
- [`timers`](#timers)
- [`timers/promises`](#timerspromises)
- [`tls`](#tls)
- [`trace_events`](#trace_events)
- [`tty`](#tty)
- [`url`](#url)
- [`util`](#util)
- [`util/types`](#utiltypes)
- [`v8`](#v8)
- [`vm`](#vm)
- [`wasi`](#wasi)
- [`worker_threads`](#worker_threads)
- [`zlib`](#zlib)

---

## `@lydell/node-pty`

### Methods

- `spawn` — module

### Properties

- `default`

## `@parcel/watcher`

### Methods

- `__nativeEventCount` — module
- `getEventsSince` — module
- `subscribe` — module
- `unsubscribe` — module
- `writeSnapshot` — module

## `@parcel/watcher-darwin-arm64`

### Methods

- `subscribe` — module

## `@parcel/watcher-darwin-x64`

### Methods

- `subscribe` — module

## `@parcel/watcher-linux-arm64-glibc`

### Methods

- `subscribe` — module

## `@parcel/watcher-linux-arm64-musl`

### Methods

- `subscribe` — module

## `@parcel/watcher-linux-x64-glibc`

### Methods

- `subscribe` — module

## `@parcel/watcher-linux-x64-musl`

### Methods

- `subscribe` — module

## `@parcel/watcher-win32-arm64`

### Methods

- `subscribe` — module

## `@parcel/watcher-win32-x64`

### Methods

- `subscribe` — module

## `@perryts/pdf`

### Methods

- `createPdf` — module
- `pdfAddLine` — module
- `pdfAddText` — module
- `pdfNewPage` — module
- `pdfSave` — module

## `__disposable__`

### Methods

- `adopt` — instance
- `defer` — instance
- `dispose` — instance
- `disposeAsync` — instance
- `disposed` — instance
- `move` — instance
- `use` — instance

## `__websocket__`

### Methods

- `addListener` — instance *(class: `Client`)*
- `close` — instance *(class: `Client`)*
- `on` — instance *(class: `Client`)*
- `ping` — instance *(class: `Client`)*
- `pong` — instance *(class: `Client`)*
- `send` — instance *(class: `Client`)*
- `terminate` — instance *(class: `Client`)*

## `argon2`

### Methods

- `hash` — module
- `verify` — module

## `assert`

### Classes

- `Assert`
- `AssertionError`

### Methods

- `deepEqual` — module
- `deepStrictEqual` — module
- `default` — module
- `doesNotMatch` — module
- `doesNotReject` — module
- `doesNotThrow` — module
- `equal` — module
- `fail` — module
- `ifError` — module
- `match` — module
- `notDeepEqual` — module
- `notDeepStrictEqual` — module
- `notEqual` — module
- `notStrictEqual` — module
- `ok` — module
- `partialDeepStrictEqual` — module
- `rejects` — module
- `strict` — module
- `strictEqual` — module
- `throws` — module

### Properties

- `strict`

## `assert/strict`

### Classes

- `Assert`
- `AssertionError`

### Methods

- `deepEqual` — module
- `deepStrictEqual` — module
- `default` — module
- `doesNotMatch` — module
- `doesNotReject` — module
- `doesNotThrow` — module
- `equal` — module
- `fail` — module
- `ifError` — module
- `match` — module
- `notDeepEqual` — module
- `notDeepStrictEqual` — module
- `notEqual` — module
- `notStrictEqual` — module
- `ok` — module
- `partialDeepStrictEqual` — module
- `rejects` — module
- `strict` — module
- `strictEqual` — module
- `throws` — module

### Properties

- `strict`

## `async_hooks`

### Classes

- `AsyncLocalStorage`
- `AsyncResource`

### Methods

- `asyncId` — instance *(class: `AsyncResource`)*
- `bind` — module *(class: `AsyncLocalStorage`)*
- `bind` — module *(class: `AsyncResource`)*
- `bind` — instance *(class: `AsyncResource`)*
- `createHook` — module
- `disable` — instance
- `emitDestroy` — instance *(class: `AsyncResource`)*
- `enable` — instance *(class: `AsyncHook`)*
- `enterWith` — instance
- `executionAsyncId` — module
- `executionAsyncResource` — module
- `exit` — instance
- `getStore` — instance
- `run` — instance
- `runInAsyncScope` — instance *(class: `AsyncResource`)*
- `snapshot` — module *(class: `AsyncLocalStorage`)*
- `triggerAsyncId` — module
- `triggerAsyncId` — instance *(class: `AsyncResource`)*

### Properties

- `asyncWrapProviders`
- `default`

## `bcrypt`

### Methods

- `compare` — module
- `compareSync` — module
- `genSalt` — module
- `genSaltSync` — module
- `hash` — module
- `hashSync` — module

## `better-sqlite3`

### Methods

- `aggregate` — instance
- `all` — instance
- `bind` — instance
- `close` — instance
- `columns` — instance
- `default` — module
- `defaultSafeIntegers` — instance
- `exec` — instance
- `expand` — instance
- `function` — instance
- `get` — instance
- `iterate` — instance
- `loadExtension` — instance
- `pluck` — instance
- `pragma` — instance
- `prepare` — instance
- `raw` — instance
- `run` — instance
- `safeIntegers` — instance
- `serialize` — instance
- `transaction` — instance
- `unsafeMode` — instance

## `buffer`

### Classes

- `Blob`
- `Buffer`
- `File`

### Methods

- `atob` — module
- `btoa` — module
- `isAscii` — module
- `isUtf8` — module
- `resolveObjectURL` — module
- `transcode` — module

### Properties

- `INSPECT_MAX_BYTES`
- `constants`
- `kMaxLength`
- `kStringMaxLength`

## `bun`

### Classes

- `Transpiler`

### Methods

- `Glob` — module
- `SQL` — module
- `Terminal` — module
- `Transpiler` — module
- `build` — module
- `connect` — module
- `deepEquals` — module
- `file` — module
- `fileURLToPath` — module
- `gc` — module
- `generateHeapSnapshot` — module
- `hash` — module
- `listen` — module
- `pathToFileURL` — module
- `plugin` — module ⚠ **stub** — setup runs synchronously; runtime loader hooks and clearAll are inert (#10100)
- `scan` — instance *(class: `Transpiler`)*
- `scanImports` — instance *(class: `Transpiler`)*
- `serve` — module
- `sleep` — module
- `sleepSync` — module
- `spawn` — module
- `stringWidth` — module
- `stripANSI` — module
- `transform` — instance *(class: `Transpiler`)*
- `transformSync` — instance *(class: `Transpiler`)*
- `unsupported` — module
- `which` — module
- `wrapAnsi` — module
- `write` — module
- `zstdDecompress` — module
- `zstdDecompressSync` — module

### Properties

- `JSONL`
- `TOML`
- `YAML`
- `ant`
- `isStandaloneExecutable`
- `semver`
- `stderr`
- `stdin`
- `stdout`
- `version`

## `bun-pty`

### Methods

- `spawn` — module

### Properties

- `default`

## `bun:ffi`

### Methods

- `CFunction` — module
- `CString` — module
- `JSCallback` — module
- `dlopen` — module
- `linkSymbols` — module
- `ptr` — module
- `toArrayBuffer` — module
- `toBuffer` — module
- `viewSource` — module

### Properties

- `FFIType`
- `read`
- `suffix`

## `bun:jsc`

### Methods

- `heapStats` — module

## `bun:sqlite`

### Classes

- `Database`
- `Statement`

### Methods

- `Database` — module
- `all` — instance *(class: `Statement`)*
- `close` — instance *(class: `Database`)*
- `finalize` — instance *(class: `Statement`)*
- `get` — instance *(class: `Statement`)*
- `loadExtension` — instance *(class: `Database`)*
- `prepare` — instance *(class: `Database`)*
- `query` — instance *(class: `Database`)*
- `run` — instance *(class: `Database`)*
- `run` — instance *(class: `Statement`)*
- `safeIntegers` — instance *(class: `Statement`)*
- `serialize` — instance *(class: `Database`)*
- `transaction` — instance *(class: `Database`)*
- `values` — instance *(class: `Statement`)*

### Properties

- `filename`
- `inTransaction`

## `child_process`

### Classes

- `ChildProcess`

### Methods

- `_forkChild` — module
- `exec` — module
- `execFile` — module
- `execFileSync` — module
- `execSync` — module
- `fork` — module
- `spawn` — module
- `spawnSync` — module

### Properties

- `default`

## `cluster`

### Classes

- `Worker`

### Methods

- `disconnect` — module
- `fork` — module
- `setupMaster` — module
- `setupPrimary` — module

### Properties

- `SCHED_NONE`
- `SCHED_RR`
- `default`
- `isMaster`
- `isPrimary`
- `isWorker`
- `schedulingPolicy`
- `settings`
- `workers`

## `console`

### Classes

- `Console`

### Methods

- `assert` — module
- `clear` — module
- `context` — module
- `count` — module
- `countReset` — module
- `createTask` — module
- `debug` — module
- `dir` — module
- `dirxml` — module
- `error` — module
- `group` — module
- `groupCollapsed` — module
- `groupEnd` — module
- `info` — module
- `log` — module
- `profile` — module
- `profileEnd` — module
- `table` — module
- `time` — module
- `timeEnd` — module
- `timeLog` — module
- `timeStamp` — module
- `trace` — module
- `warn` — module

## `constants`

### Properties

- `COPYFILE_EXCL`
- `COPYFILE_FICLONE`
- `COPYFILE_FICLONE_FORCE`
- `DH_CHECK_P_NOT_PRIME`
- `DH_CHECK_P_NOT_SAFE_PRIME`
- `DH_NOT_SUITABLE_GENERATOR`
- `DH_UNABLE_TO_CHECK_GENERATOR`
- `E2BIG`
- `EACCES`
- `EADDRINUSE`
- `EADDRNOTAVAIL`
- `EAFNOSUPPORT`
- `EAGAIN`
- `EALREADY`
- `EBADF`
- `EBADMSG`
- `EBUSY`
- `ECANCELED`
- `ECHILD`
- `ECONNABORTED`
- `ECONNREFUSED`
- `ECONNRESET`
- `EDEADLK`
- `EDESTADDRREQ`
- `EDOM`
- `EDQUOT`
- `EEXIST`
- `EFAULT`
- `EFBIG`
- `EHOSTUNREACH`
- `EIDRM`
- `EILSEQ`
- `EINPROGRESS`
- `EINTR`
- `EINVAL`
- `EIO`
- `EISCONN`
- `EISDIR`
- `ELOOP`
- `EMFILE`
- `EMLINK`
- `EMSGSIZE`
- `EMULTIHOP`
- `ENAMETOOLONG`
- `ENETDOWN`
- `ENETRESET`
- `ENETUNREACH`
- `ENFILE`
- `ENGINE_METHOD_ALL`
- `ENGINE_METHOD_CIPHERS`
- `ENGINE_METHOD_DH`
- `ENGINE_METHOD_DIGESTS`
- `ENGINE_METHOD_DSA`
- `ENGINE_METHOD_EC`
- `ENGINE_METHOD_NONE`
- `ENGINE_METHOD_PKEY_ASN1_METHS`
- `ENGINE_METHOD_PKEY_METHS`
- `ENGINE_METHOD_RAND`
- `ENGINE_METHOD_RSA`
- `ENOBUFS`
- `ENODATA`
- `ENODEV`
- `ENOENT`
- `ENOEXEC`
- `ENOLCK`
- `ENOLINK`
- `ENOMEM`
- `ENOMSG`
- `ENOPROTOOPT`
- `ENOSPC`
- `ENOSR`
- `ENOSTR`
- `ENOSYS`
- `ENOTCONN`
- `ENOTDIR`
- `ENOTEMPTY`
- `ENOTSOCK`
- `ENOTSUP`
- `ENOTTY`
- `ENXIO`
- `EOPNOTSUPP`
- `EOVERFLOW`
- `EPERM`
- `EPIPE`
- `EPROTO`
- `EPROTONOSUPPORT`
- `EPROTOTYPE`
- `ERANGE`
- `EROFS`
- `ESPIPE`
- `ESRCH`
- `ESTALE`
- `ETIME`
- `ETIMEDOUT`
- `ETXTBSY`
- `EWOULDBLOCK`
- `EXDEV`
- `F_OK`
- `OPENSSL_VERSION_NUMBER`
- `O_APPEND`
- `O_CREAT`
- `O_DIRECT`
- `O_DIRECTORY`
- `O_DSYNC`
- `O_EXCL`
- `O_NOATIME`
- `O_NOCTTY`
- `O_NOFOLLOW`
- `O_NONBLOCK`
- `O_RDONLY`
- `O_RDWR`
- `O_SYMLINK`
- `O_SYNC`
- `O_TRUNC`
- `O_WRONLY`
- `POINT_CONVERSION_COMPRESSED`
- `POINT_CONVERSION_HYBRID`
- `POINT_CONVERSION_UNCOMPRESSED`
- `PRIORITY_ABOVE_NORMAL`
- `PRIORITY_BELOW_NORMAL`
- `PRIORITY_HIGH`
- `PRIORITY_HIGHEST`
- `PRIORITY_LOW`
- `PRIORITY_NORMAL`
- `RSA_NO_PADDING`
- `RSA_PKCS1_OAEP_PADDING`
- `RSA_PKCS1_PADDING`
- `RSA_PKCS1_PSS_PADDING`
- `RSA_PSS_SALTLEN_AUTO`
- `RSA_PSS_SALTLEN_DIGEST`
- `RSA_PSS_SALTLEN_MAX_SIGN`
- `RSA_SSLV23_PADDING`
- `RSA_X931_PADDING`
- `RTLD_DEEPBIND`
- `RTLD_GLOBAL`
- `RTLD_LAZY`
- `RTLD_LOCAL`
- `RTLD_NOW`
- `R_OK`
- `SIGABRT`
- `SIGALRM`
- `SIGBUS`
- `SIGCHLD`
- `SIGCONT`
- `SIGFPE`
- `SIGHUP`
- `SIGILL`
- `SIGINFO`
- `SIGINT`
- `SIGIO`
- `SIGIOT`
- `SIGKILL`
- `SIGPIPE`
- `SIGPOLL`
- `SIGPROF`
- `SIGPWR`
- `SIGQUIT`
- `SIGSEGV`
- `SIGSTKFLT`
- `SIGSTOP`
- `SIGSYS`
- `SIGTERM`
- `SIGTRAP`
- `SIGTSTP`
- `SIGTTIN`
- `SIGTTOU`
- `SIGURG`
- `SIGUSR1`
- `SIGUSR2`
- `SIGVTALRM`
- `SIGWINCH`
- `SIGXCPU`
- `SIGXFSZ`
- `SSL_OP_ALL`
- `SSL_OP_ALLOW_NO_DHE_KEX`
- `SSL_OP_ALLOW_UNSAFE_LEGACY_RENEGOTIATION`
- `SSL_OP_CIPHER_SERVER_PREFERENCE`
- `SSL_OP_CISCO_ANYCONNECT`
- `SSL_OP_COOKIE_EXCHANGE`
- `SSL_OP_CRYPTOPRO_TLSEXT_BUG`
- `SSL_OP_DONT_INSERT_EMPTY_FRAGMENTS`
- `SSL_OP_LEGACY_SERVER_CONNECT`
- `SSL_OP_NO_COMPRESSION`
- `SSL_OP_NO_ENCRYPT_THEN_MAC`
- `SSL_OP_NO_QUERY_MTU`
- `SSL_OP_NO_RENEGOTIATION`
- `SSL_OP_NO_SESSION_RESUMPTION_ON_RENEGOTIATION`
- `SSL_OP_NO_SSLv2`
- `SSL_OP_NO_SSLv3`
- `SSL_OP_NO_TICKET`
- `SSL_OP_NO_TLSv1`
- `SSL_OP_NO_TLSv1_1`
- `SSL_OP_NO_TLSv1_2`
- `SSL_OP_NO_TLSv1_3`
- `SSL_OP_PRIORITIZE_CHACHA`
- `SSL_OP_TLS_ROLLBACK_BUG`
- `S_IFBLK`
- `S_IFCHR`
- `S_IFDIR`
- `S_IFIFO`
- `S_IFLNK`
- `S_IFMT`
- `S_IFREG`
- `S_IFSOCK`
- `S_IRGRP`
- `S_IROTH`
- `S_IRUSR`
- `S_IRWXG`
- `S_IRWXO`
- `S_IRWXU`
- `S_IWGRP`
- `S_IWOTH`
- `S_IWUSR`
- `S_IXGRP`
- `S_IXOTH`
- `S_IXUSR`
- `TLS1_1_VERSION`
- `TLS1_2_VERSION`
- `TLS1_3_VERSION`
- `TLS1_VERSION`
- `UV_DIRENT_BLOCK`
- `UV_DIRENT_CHAR`
- `UV_DIRENT_DIR`
- `UV_DIRENT_FIFO`
- `UV_DIRENT_FILE`
- `UV_DIRENT_LINK`
- `UV_DIRENT_SOCKET`
- `UV_DIRENT_UNKNOWN`
- `UV_FS_COPYFILE_EXCL`
- `UV_FS_COPYFILE_FICLONE`
- `UV_FS_COPYFILE_FICLONE_FORCE`
- `UV_FS_O_FILEMAP`
- `UV_FS_O_RANDOM`
- `UV_FS_O_SEQUENTIAL`
- `UV_FS_O_SHORT_LIVED`
- `UV_FS_O_TEMPORARY`
- `UV_FS_SYMLINK_DIR`
- `UV_FS_SYMLINK_JUNCTION`
- `W_OK`
- `X_OK`
- `default`
- `defaultCoreCipherList`

## `crypto`

### Classes

- `Cipheriv`
- `Decipheriv`
- `DiffieHellman`
- `DiffieHellmanGroup`
- `ECDH`
- `KeyObject`
- `X509Certificate`

### Methods

- `Hash` — module
- `Hmac` — module
- `Sign` — module
- `Verify` — module
- `argon2` — module
- `argon2Sync` — module
- `checkPrime` — module
- `checkPrimeSync` — module
- `createCipheriv` — module
- `createDecipheriv` — module
- `createDiffieHellman` — module
- `createDiffieHellmanGroup` — module
- `createECDH` — module
- `createHash` — module
- `createHmac` — module
- `createMac` — module
- `createPrivateKey` — module
- `createPublicKey` — module
- `createSecretKey` — module
- `createSign` — module
- `createSign` — module
- `createVerify` — module
- `createVerify` — module
- `decapsulate` — module
- `diffieHellman` — module
- `encapsulate` — module
- `generateKey` — module
- `generateKeyPair` — module
- `generateKeyPairSync` — module
- `generateKeyPairSync` — module
- `generateKeySync` — module
- `generatePrime` — module
- `generatePrimeSync` — module
- `getCipherInfo` — module
- `getCiphers` — module
- `getCurves` — module
- `getDiffieHellman` — module
- `getFips` — module
- `getHashes` — module
- `getMacs` — module
- `getRandomValues` — module
- `hash` — module
- `hkdf` — module
- `hkdfSync` — module
- `parsePKCS12` — module
- `pbkdf2` — module
- `pbkdf2Sync` — module
- `privateDecrypt` — module
- `privateEncrypt` — module
- `publicDecrypt` — module
- `publicEncrypt` — module
- `randomBytes` — module
- `randomFill` — module
- `randomFillSync` — module
- `randomInt` — module
- `randomInt` — module
- `randomUUID` — module
- `randomUUIDv7` — module
- `scrypt` — module
- `scryptSync` — module
- `secureHeapUsed` — module
- `setFips` — module
- `sign` — module
- `timingSafeEqual` — module
- `verify` — module

### Properties

- `Certificate`
- `constants`
- `subtle`
- `webcrypto`

## `dgram`

### Classes

- `Socket`

### Methods

- `Socket` — module
- `addListener` — instance *(class: `Socket`)*
- `addMembership` — instance *(class: `Socket`)*
- `addSourceSpecificMembership` — instance *(class: `Socket`)*
- `address` — instance *(class: `Socket`)*
- `bind` — instance *(class: `Socket`)*
- `close` — instance *(class: `Socket`)*
- `connect` — instance *(class: `Socket`)*
- `createSocket` — module
- `disconnect` — instance *(class: `Socket`)*
- `dropMembership` — instance *(class: `Socket`)*
- `dropSourceSpecificMembership` — instance *(class: `Socket`)*
- `emit` — instance *(class: `Socket`)*
- `eventNames` — instance *(class: `Socket`)*
- `getRecvBufferSize` — instance *(class: `Socket`)*
- `getSendBufferSize` — instance *(class: `Socket`)*
- `getSendQueueCount` — instance *(class: `Socket`)*
- `getSendQueueSize` — instance *(class: `Socket`)*
- `listenerCount` — instance *(class: `Socket`)*
- `off` — instance *(class: `Socket`)*
- `on` — instance *(class: `Socket`)*
- `once` — instance *(class: `Socket`)*
- `ref` — instance *(class: `Socket`)*
- `remoteAddress` — instance *(class: `Socket`)*
- `removeListener` — instance *(class: `Socket`)*
- `send` — instance *(class: `Socket`)*
- `sendto` — instance *(class: `Socket`)*
- `setBroadcast` — instance *(class: `Socket`)*
- `setMulticastInterface` — instance *(class: `Socket`)*
- `setMulticastLoopback` — instance *(class: `Socket`)*
- `setMulticastTTL` — instance *(class: `Socket`)*
- `setRecvBufferSize` — instance *(class: `Socket`)*
- `setSendBufferSize` — instance *(class: `Socket`)*
- `setTTL` — instance *(class: `Socket`)*
- `unref` — instance *(class: `Socket`)*

### Properties

- `default`

## `diagnostics_channel`

### Classes

- `BoundedChannel`
- `Channel`

### Methods

- `boundedChannel` — module
- `channel` — module
- `hasSubscribers` — module
- `subscribe` — module
- `tracingChannel` — module
- `unsubscribe` — module

### Properties

- `default`

## `dns`

### Classes

- `Resolver`

### Methods

- `Resolver` — module
- `cancel` — instance *(class: `Resolver`)*
- `getDefaultResultOrder` — module
- `getServers` — module
- `getServers` — instance *(class: `Resolver`)*
- `lookup` — module
- `lookupService` — module
- `resolve` — module
- `resolve` — instance *(class: `Resolver`)*
- `resolve4` — module
- `resolve4` — instance *(class: `Resolver`)*
- `resolve6` — module
- `resolve6` — instance *(class: `Resolver`)*
- `resolveAny` — module
- `resolveAny` — instance *(class: `Resolver`)*
- `resolveCaa` — module
- `resolveCaa` — instance *(class: `Resolver`)*
- `resolveCname` — module
- `resolveCname` — instance *(class: `Resolver`)*
- `resolveMx` — module
- `resolveMx` — instance *(class: `Resolver`)*
- `resolveNaptr` — module
- `resolveNaptr` — instance *(class: `Resolver`)*
- `resolveNs` — module
- `resolveNs` — instance *(class: `Resolver`)*
- `resolvePtr` — module
- `resolvePtr` — instance *(class: `Resolver`)*
- `resolveSoa` — module
- `resolveSoa` — instance *(class: `Resolver`)*
- `resolveSrv` — module
- `resolveSrv` — instance *(class: `Resolver`)*
- `resolveTlsa` — module
- `resolveTlsa` — instance *(class: `Resolver`)*
- `resolveTxt` — module
- `resolveTxt` — instance *(class: `Resolver`)*
- `reverse` — module
- `reverse` — instance *(class: `Resolver`)*
- `setDefaultResultOrder` — module
- `setLocalAddress` — instance *(class: `Resolver`)*
- `setServers` — module
- `setServers` — instance *(class: `Resolver`)*

### Properties

- `ADDRCONFIG`
- `ADDRCONFIG`
- `ADDRGETNETWORKPARAMS`
- `ADDRGETNETWORKPARAMS`
- `ALL`
- `ALL`
- `BADFAMILY`
- `BADFAMILY`
- `BADFLAGS`
- `BADFLAGS`
- `BADHINTS`
- `BADHINTS`
- `BADNAME`
- `BADNAME`
- `BADQUERY`
- `BADQUERY`
- `BADRESP`
- `BADRESP`
- `BADSTR`
- `BADSTR`
- `CANCELLED`
- `CANCELLED`
- `CONNREFUSED`
- `CONNREFUSED`
- `DESTRUCTION`
- `DESTRUCTION`
- `EOF`
- `EOF`
- `FILE`
- `FILE`
- `FORMERR`
- `FORMERR`
- `LOADIPHLPAPI`
- `LOADIPHLPAPI`
- `NODATA`
- `NODATA`
- `NOMEM`
- `NOMEM`
- `NONAME`
- `NONAME`
- `NOTFOUND`
- `NOTFOUND`
- `NOTIMP`
- `NOTIMP`
- `NOTINITIALIZED`
- `NOTINITIALIZED`
- `REFUSED`
- `REFUSED`
- `SERVFAIL`
- `SERVFAIL`
- `TIMEOUT`
- `TIMEOUT`
- `V4MAPPED`
- `V4MAPPED`
- `default`
- `promises`

## `dns/promises`

### Classes

- `Resolver`

### Methods

- `Resolver` — module
- `cancel` — instance *(class: `Resolver`)*
- `getDefaultResultOrder` — module
- `getServers` — module
- `getServers` — instance *(class: `Resolver`)*
- `lookup` — module
- `lookupService` — module
- `resolve` — module
- `resolve` — instance *(class: `Resolver`)*
- `resolve4` — module
- `resolve4` — instance *(class: `Resolver`)*
- `resolve6` — module
- `resolve6` — instance *(class: `Resolver`)*
- `resolveAny` — module
- `resolveAny` — instance *(class: `Resolver`)*
- `resolveCaa` — module
- `resolveCaa` — instance *(class: `Resolver`)*
- `resolveCname` — module
- `resolveCname` — instance *(class: `Resolver`)*
- `resolveMx` — module
- `resolveMx` — instance *(class: `Resolver`)*
- `resolveNaptr` — module
- `resolveNaptr` — instance *(class: `Resolver`)*
- `resolveNs` — module
- `resolveNs` — instance *(class: `Resolver`)*
- `resolvePtr` — module
- `resolvePtr` — instance *(class: `Resolver`)*
- `resolveSoa` — module
- `resolveSoa` — instance *(class: `Resolver`)*
- `resolveSrv` — module
- `resolveSrv` — instance *(class: `Resolver`)*
- `resolveTlsa` — module
- `resolveTlsa` — instance *(class: `Resolver`)*
- `resolveTxt` — module
- `resolveTxt` — instance *(class: `Resolver`)*
- `reverse` — module
- `reverse` — instance *(class: `Resolver`)*
- `setDefaultResultOrder` — module
- `setLocalAddress` — instance *(class: `Resolver`)*
- `setServers` — module
- `setServers` — instance *(class: `Resolver`)*

### Properties

- `ADDRGETNETWORKPARAMS`
- `BADFAMILY`
- `BADFLAGS`
- `BADHINTS`
- `BADNAME`
- `BADQUERY`
- `BADRESP`
- `BADSTR`
- `CANCELLED`
- `CONNREFUSED`
- `DESTRUCTION`
- `EOF`
- `FILE`
- `FORMERR`
- `LOADIPHLPAPI`
- `NODATA`
- `NOMEM`
- `NONAME`
- `NOTFOUND`
- `NOTIMP`
- `NOTINITIALIZED`
- `REFUSED`
- `SERVFAIL`
- `TIMEOUT`
- `default`

## `domain`

### Classes

- `Domain`

### Methods

- `Domain` — module
- `add` — instance
- `addListener` — instance
- `bind` — instance
- `create` — module
- `createDomain` — module
- `emit` — instance
- `enter` — instance
- `exit` — instance
- `intercept` — instance
- `on` — instance
- `remove` — instance
- `run` — instance

### Properties

- `_stack`
- `active`
- `members`

## `events`

### Classes

- `EventEmitter`
- `EventEmitterAsyncResource`

### Methods

- `EventEmitter` — module
- `EventEmitterAsyncResource` — module
- `addAbortListener` — module
- `addListener` — instance
- `asyncId` — instance *(class: `EventEmitterAsyncResource`)*
- `asyncResource` — instance *(class: `EventEmitterAsyncResource`)*
- `domain` — instance
- `emit` — instance
- `emitDestroy` — instance *(class: `EventEmitterAsyncResource`)*
- `eventNames` — instance
- `getEventListeners` — module
- `getMaxListeners` — instance
- `getMaxListeners` — module
- `init` — module
- `listenerCount` — instance
- `listenerCount` — module
- `listeners` — instance
- `off` — instance
- `on` — instance
- `on` — module
- `once` — instance
- `once` — module
- `prependListener` — instance
- `prependOnceListener` — instance
- `rawListeners` — instance
- `removeAllListeners` — instance
- `removeListener` — instance
- `setMaxListeners` — instance
- `setMaxListeners` — module
- `triggerAsyncId` — instance *(class: `EventEmitterAsyncResource`)*

### Properties

- `captureRejectionSymbol`
- `captureRejections`
- `default`
- `defaultMaxListeners`
- `errorMonitor`
- `usingDomains`

## `fetch`

### Classes

- `Blob`
- `FormData`
- `Headers`
- `Request`
- `Response`

### Methods

- `default` — module

## `ffi`

### Methods

- `dlopen` — module
- `getRawPointer` — module
- `toArrayBuffer` — module
- `toBuffer` — module
- `toString` — module

### Properties

- `suffix`

## `fs`

### Classes

- `Dir`
- `Dirent`
- `FileReadStream`
- `FileWriteStream`
- `ReadStream`
- `Stats`
- `Utf8Stream`
- `WriteStream`

### Methods

- `_toUnixTimestamp` — module
- `_toUnixTimestamp` — module
- `access` — module
- `accessSync` — module
- `appendFile` — module
- `appendFileSync` — module
- `chmod` — module
- `chmodSync` — module
- `chown` — module
- `chownSync` — module
- `close` — module
- `closeSync` — module
- `copyFile` — module
- `copyFileSync` — module
- `cp` — module
- `cpSync` — module
- `createReadStream` — module
- `createWriteStream` — module
- `exists` — module
- `existsSync` — module
- `fchmod` — module
- `fchmodSync` — module
- `fchown` — module
- `fchownSync` — module
- `fdatasync` — module
- `fdatasyncSync` — module
- `fstat` — module
- `fstatSync` — module
- `fsync` — module
- `fsyncSync` — module
- `ftruncate` — module
- `ftruncateSync` — module
- `futimes` — module
- `futimesSync` — module
- `glob` — module
- `globSync` — module
- `lchmod` — module
- `lchmodSync` — module
- `lchown` — module
- `lchownSync` — module
- `link` — module
- `linkSync` — module
- `lstat` — module
- `lstatSync` — module
- `lutimes` — module
- `lutimesSync` — module
- `mkdir` — module
- `mkdirSync` — module
- `mkdtemp` — module
- `mkdtempDisposableSync` — module
- `mkdtempSync` — module
- `open` — module
- `openAsBlob` — module
- `openAsBlobSync` — module
- `openSync` — module
- `opendir` — module
- `opendirSync` — module
- `read` — module
- `readFile` — module
- `readFileSync` — module
- `readSync` — module
- `readdir` — module
- `readdirSync` — module
- `readlink` — module
- `readlinkSync` — module
- `readv` — module
- `readvSync` — module
- `realpath` — module
- `realpathSync` — module
- `rename` — module
- `renameSync` — module
- `rm` — module
- `rmSync` — module
- `rmdir` — module
- `rmdirSync` — module
- `stat` — module
- `statSync` — module
- `statfs` — module
- `statfsSync` — module
- `symlink` — module
- `symlinkSync` — module
- `truncate` — module
- `truncateSync` — module
- `unlink` — module
- `unlinkSync` — module
- `unwatchFile` — module
- `utimes` — module
- `utimesSync` — module
- `watch` — module
- `watchFile` — module
- `write` — module
- `writeFile` — module
- `writeFileSync` — module
- `writeSync` — module
- `writev` — module
- `writevSync` — module

### Properties

- `constants`
- `promises`

## `fs/promises`

### Methods

- `access` — module
- `appendFile` — module
- `chmod` — module
- `chown` — module
- `copyFile` — module
- `cp` — module
- `glob` — module
- `lchmod` — module
- `lchown` — module
- `link` — module
- `lstat` — module
- `lutimes` — module
- `mkdir` — module
- `mkdtemp` — module
- `mkdtempDisposable` — module
- `open` — module
- `opendir` — module
- `pull` — instance *(class: `FileHandle`)*
- `pullSync` — instance *(class: `FileHandle`)*
- `readFile` — module
- `readdir` — module
- `readlink` — module
- `realpath` — module
- `rename` — module
- `rm` — module
- `rmdir` — module
- `stat` — module
- `statfs` — module
- `symlink` — module
- `truncate` — module
- `unlink` — module
- `utimes` — module
- `watch` — module
- `writeFile` — module
- `writer` — instance *(class: `FileHandle`)*

### Properties

- `constants`
- `default`

## `http`

### Classes

- `Agent`
- `ClientRequest`
- `IncomingMessage`
- `IncomingMessage`
- `OutgoingMessage`
- `OutgoingMessage`
- `Server`
- `Server`
- `ServerResponse`
- `ServerResponse`
- `WebSocket`

### Methods

- `Agent` — module
- `Server` — module
- `__get_aborted` — instance *(class: `ClientRequest`)*
- `__get_aborted` — instance *(class: `IncomingMessage`)*
- `__get_complete` — instance *(class: `IncomingMessage`)*
- `__get_connection` — instance *(class: `IncomingMessage`)*
- `__get_connection` — instance *(class: `ClientRequest`)*
- `__get_defaultPort` — instance *(class: `Agent`)*
- `__get_destroyed` — instance *(class: `Agent`)*
- `__get_destroyed` — instance *(class: `ClientRequest`)*
- `__get_destroyed` — instance *(class: `IncomingMessage`)*
- `__get_finished` — instance *(class: `ClientRequest`)*
- `__get_freeSockets` — instance *(class: `Agent`)*
- `__get_headers` — instance *(class: `IncomingMessage`)*
- `__get_headersSent` — instance *(class: `ServerResponse`)*
- `__get_headersTimeout` — instance *(class: `HttpServer`)*
- `__get_host` — instance *(class: `ClientRequest`)*
- `__get_httpVersion` — instance *(class: `IncomingMessage`)*
- `__get_httpVersionMajor` — instance *(class: `IncomingMessage`)*
- `__get_httpVersionMinor` — instance *(class: `IncomingMessage`)*
- `__get_keepAlive` — instance *(class: `Agent`)*
- `__get_keepAliveMsecs` — instance *(class: `Agent`)*
- `__get_keepAliveTimeout` — instance *(class: `HttpServer`)*
- `__get_keepAliveTimeoutBuffer` — instance *(class: `HttpServer`)*
- `__get_listening` — instance *(class: `HttpServer`)*
- `__get_maxFreeSockets` — instance *(class: `Agent`)*
- `__get_maxHeadersCount` — instance *(class: `HttpServer`)*
- `__get_maxHeadersCount` — instance *(class: `ClientRequest`)*
- `__get_maxRequestsPerSocket` — instance *(class: `HttpServer`)*
- `__get_maxSockets` — instance *(class: `Agent`)*
- `__get_maxTotalSockets` — instance *(class: `Agent`)*
- `__get_method` — instance *(class: `ClientRequest`)*
- `__get_method` — instance *(class: `IncomingMessage`)*
- `__get_path` — instance *(class: `ClientRequest`)*
- `__get_protocol` — instance *(class: `Agent`)*
- `__get_protocol` — instance *(class: `ClientRequest`)*
- `__get_rawHeaders` — instance *(class: `IncomingMessage`)*
- `__get_req` — instance *(class: `IncomingMessage`)*
- `__get_requestTimeout` — instance *(class: `HttpServer`)*
- `__get_requests` — instance *(class: `Agent`)*
- `__get_reusedSocket` — instance *(class: `ClientRequest`)*
- `__get_socket` — instance *(class: `IncomingMessage`)*
- `__get_socket` — instance *(class: `ClientRequest`)*
- `__get_sockets` — instance *(class: `Agent`)*
- `__get_statusCode` — instance *(class: `IncomingMessage`)*
- `__get_statusCode` — instance *(class: `ServerResponse`)*
- `__get_statusMessage` — instance *(class: `IncomingMessage`)*
- `__get_timeout` — instance *(class: `HttpServer`)*
- `__get_trailers` — instance *(class: `IncomingMessage`)*
- `__get_url` — instance *(class: `IncomingMessage`)*
- `__get_writableEnded` — instance *(class: `ClientRequest`)*
- `__get_writableEnded` — instance *(class: `ServerResponse`)*
- `__get_writableFinished` — instance *(class: `ClientRequest`)*
- `__get_writableFinished` — instance *(class: `ServerResponse`)*
- `__set_headersTimeout` — instance *(class: `HttpServer`)*
- `__set_keepAlive` — instance *(class: `Agent`)*
- `__set_keepAliveMsecs` — instance *(class: `Agent`)*
- `__set_keepAliveTimeout` — instance *(class: `HttpServer`)*
- `__set_keepAliveTimeoutBuffer` — instance *(class: `HttpServer`)*
- `__set_maxFreeSockets` — instance *(class: `Agent`)*
- `__set_maxHeadersCount` — instance *(class: `HttpServer`)*
- `__set_maxRequestsPerSocket` — instance *(class: `HttpServer`)*
- `__set_maxSockets` — instance *(class: `Agent`)*
- `__set_maxTotalSockets` — instance *(class: `Agent`)*
- `__set_protocol` — instance *(class: `Agent`)*
- `__set_requestTimeout` — instance *(class: `HttpServer`)*
- `__set_sendDate` — instance *(class: `ServerResponse`)*
- `__set_statusCode` — instance *(class: `ServerResponse`)*
- `__set_statusMessage` — instance *(class: `ServerResponse`)*
- `__set_strictContentLength` — instance *(class: `ServerResponse`)*
- `__set_timeout` — instance *(class: `HttpServer`)*
- `_connectionListener` — module
- `abort` — instance *(class: `ClientRequest`)*
- `addListener` — instance *(class: `HttpServer`)*
- `addListener` — instance *(class: `IncomingMessage`)*
- `addListener` — instance *(class: `ServerResponse`)*
- `addTrailers` — instance *(class: `ServerResponse`)*
- `address` — instance *(class: `HttpServer`)*
- `appendHeader` — instance *(class: `ServerResponse`)*
- `clearTimeout` — instance *(class: `ClientRequest`)*
- `close` — instance *(class: `Agent`)*
- `close` — instance *(class: `HttpServer`)*
- `closeAllConnections` — instance *(class: `HttpServer`)*
- `closeIdleConnections` — instance *(class: `HttpServer`)*
- `complete` — instance *(class: `IncomingMessage`)*
- `connection` — instance *(class: `IncomingMessage`)*
- `cork` — instance *(class: `ClientRequest`)*
- `cork` — instance *(class: `ServerResponse`)*
- `createServer` — module
- `createServer` — module
- `defaultPort` — instance *(class: `Agent`)*
- `destroy` — instance *(class: `Agent`)*
- `destroy` — instance *(class: `IncomingMessage`)*
- `destroy` — instance *(class: `ClientRequest`)*
- `destroyed` — instance *(class: `Agent`)*
- `end` — instance *(class: `ServerResponse`)*
- `flushHeaders` — instance *(class: `ClientRequest`)*
- `flushHeaders` — instance *(class: `ServerResponse`)*
- `freeSockets` — instance *(class: `Agent`)*
- `get` — module
- `getHeader` — instance *(class: `ClientRequest`)*
- `getHeader` — instance *(class: `ServerResponse`)*
- `getHeaderNames` — instance *(class: `ClientRequest`)*
- `getHeaderNames` — instance *(class: `ServerResponse`)*
- `getHeaders` — instance *(class: `ClientRequest`)*
- `getHeaders` — instance *(class: `ServerResponse`)*
- `getName` — instance *(class: `Agent`)*
- `getRawHeaderNames` — instance *(class: `ClientRequest`)*
- `getStatus` — instance *(class: `ServerResponse`)*
- `hasHeader` — instance *(class: `ClientRequest`)*
- `hasHeader` — instance *(class: `ServerResponse`)*
- `headers` — instance *(class: `IncomingMessage`)*
- `headersTimeout` — instance *(class: `HttpServer`)*
- `httpVersion` — instance *(class: `IncomingMessage`)*
- `httpVersionMajor` — instance *(class: `IncomingMessage`)*
- `httpVersionMinor` — instance *(class: `IncomingMessage`)*
- `keepAlive` — instance *(class: `Agent`)*
- `keepAliveMsecs` — instance *(class: `Agent`)*
- `keepAliveTimeout` — instance *(class: `HttpServer`)*
- `keepAliveTimeoutBuffer` — instance *(class: `HttpServer`)*
- `keepSocketAlive` — instance *(class: `Agent`)* ⚠ **stub** — reqwest owns the keep-alive pool; per-socket hooks are no-ops, warns once (#4917)
- `listen` — instance *(class: `HttpServer`)*
- `listenerCount` — instance *(class: `ClientRequest`)*
- `listening` — instance *(class: `HttpServer`)*
- `maxFreeSockets` — instance *(class: `Agent`)*
- `maxHeadersCount` — instance *(class: `HttpServer`)*
- `maxRequestsPerSocket` — instance *(class: `HttpServer`)*
- `maxSockets` — instance *(class: `Agent`)*
- `maxTotalSockets` — instance *(class: `Agent`)*
- `method` — instance *(class: `IncomingMessage`)*
- `on` — instance *(class: `HttpServer`)*
- `on` — instance *(class: `IncomingMessage`)*
- `on` — instance *(class: `ServerResponse`)*
- `once` — instance *(class: `IncomingMessage`)*
- `once` — instance *(class: `ClientRequest`)*
- `pause` — instance *(class: `IncomingMessage`)*
- `protocol` — instance *(class: `Agent`)*
- `rawHeaders` — instance *(class: `IncomingMessage`)*
- `read` — instance *(class: `IncomingMessage`)*
- `ref` — instance *(class: `HttpServer`)*
- `removeHeader` — instance *(class: `ClientRequest`)*
- `removeHeader` — instance *(class: `ServerResponse`)*
- `req` — instance *(class: `IncomingMessage`)*
- `request` — module
- `requestTimeout` — instance *(class: `HttpServer`)*
- `requests` — instance *(class: `Agent`)*
- `resume` — instance *(class: `IncomingMessage`)*
- `reuseSocket` — instance *(class: `Agent`)* ⚠ **stub** — reqwest owns the keep-alive pool; per-socket hooks are no-ops, warns once (#4917)
- `setEncoding` — instance *(class: `IncomingMessage`)*
- `setGlobalProxyFromEnv` — module
- `setHeader` — instance *(class: `ClientRequest`)*
- `setHeader` — instance *(class: `ServerResponse`)*
- `setHeaders` — instance *(class: `ServerResponse`)*
- `setMaxIdleHTTPParsers` — module
- `setNoDelay` — instance *(class: `ClientRequest`)*
- `setSocketKeepAlive` — instance *(class: `ClientRequest`)*
- `setStatus` — instance *(class: `ServerResponse`)*
- `setTimeout` — instance *(class: `HttpServer`)*
- `setTimeout` — instance *(class: `IncomingMessage`)*
- `setTimeout` — instance *(class: `ClientRequest`)*
- `setTimeout` — instance *(class: `ServerResponse`)*
- `socket` — instance *(class: `IncomingMessage`)*
- `sockets` — instance *(class: `Agent`)*
- `statusCode` — instance *(class: `IncomingMessage`)*
- `statusMessage` — instance *(class: `IncomingMessage`)*
- `timeout` — instance *(class: `HttpServer`)*
- `trailers` — instance *(class: `IncomingMessage`)*
- `uncork` — instance *(class: `ClientRequest`)*
- `uncork` — instance *(class: `ServerResponse`)*
- `unref` — instance *(class: `HttpServer`)*
- `url` — instance *(class: `IncomingMessage`)*
- `validateHeaderName` — module
- `validateHeaderValue` — module
- `write` — instance *(class: `ServerResponse`)*
- `writeContinue` — instance *(class: `ServerResponse`)*
- `writeEarlyHints` — instance *(class: `ServerResponse`)*
- `writeHead` — instance *(class: `ServerResponse`)*
- `writeProcessing` — instance *(class: `ServerResponse`)*

### Properties

- `METHODS`
- `STATUS_CODES`
- `globalAgent`
- `kConnectionsCheckingInterval`
- `maxHeaderSize`

## `http2`

### Classes

- `Http2ServerRequest`
- `Http2ServerResponse`

### Methods

- `connect` — module
- `createSecureServer` — module
- `createServer` — module
- `getDefaultSettings` — module
- `getPackedSettings` — module
- `getUnpackedSettings` — module
- `performServerHandshake` — module

### Properties

- `constants`
- `default`
- `sensitiveHeaders`

## `https`

### Classes

- `Agent`
- `Server`
- `Server`

### Methods

- `Agent` — module
- `Server` — module
- `__get_headersTimeout` — instance *(class: `HttpsServer`)*
- `__get_keepAliveTimeout` — instance *(class: `HttpsServer`)*
- `__get_keepAliveTimeoutBuffer` — instance *(class: `HttpsServer`)*
- `__get_listening` — instance *(class: `HttpsServer`)*
- `__get_maxHeadersCount` — instance *(class: `HttpsServer`)*
- `__get_maxRequestsPerSocket` — instance *(class: `HttpsServer`)*
- `__get_requestTimeout` — instance *(class: `HttpsServer`)*
- `__get_timeout` — instance *(class: `HttpsServer`)*
- `__set_headersTimeout` — instance *(class: `HttpsServer`)*
- `__set_keepAliveTimeout` — instance *(class: `HttpsServer`)*
- `__set_keepAliveTimeoutBuffer` — instance *(class: `HttpsServer`)*
- `__set_maxHeadersCount` — instance *(class: `HttpsServer`)*
- `__set_maxRequestsPerSocket` — instance *(class: `HttpsServer`)*
- `__set_requestTimeout` — instance *(class: `HttpsServer`)*
- `__set_timeout` — instance *(class: `HttpsServer`)*
- `addListener` — instance *(class: `HttpsServer`)*
- `address` — instance *(class: `HttpsServer`)*
- `close` — instance *(class: `HttpsServer`)*
- `closeAllConnections` — instance *(class: `HttpsServer`)*
- `closeIdleConnections` — instance *(class: `HttpsServer`)*
- `createServer` — module
- `createServer` — module
- `get` — module
- `headersTimeout` — instance *(class: `HttpsServer`)*
- `keepAliveTimeout` — instance *(class: `HttpsServer`)*
- `keepAliveTimeoutBuffer` — instance *(class: `HttpsServer`)*
- `listen` — instance *(class: `HttpsServer`)*
- `listening` — instance *(class: `HttpsServer`)*
- `maxHeadersCount` — instance *(class: `HttpsServer`)*
- `maxRequestsPerSocket` — instance *(class: `HttpsServer`)*
- `on` — instance *(class: `HttpsServer`)*
- `ref` — instance *(class: `HttpsServer`)*
- `request` — module
- `requestTimeout` — instance *(class: `HttpsServer`)*
- `setTimeout` — instance *(class: `HttpsServer`)*
- `timeout` — instance *(class: `HttpsServer`)*
- `unref` — instance *(class: `HttpsServer`)*

### Properties

- `globalAgent`

## `inspector`

### Classes

- `Session`

### Methods

- `Session` — module
- `close` — module
- `connect` — instance *(class: `Session`)*
- `connectToMainThread` — instance *(class: `Session`)*
- `debug` — module *(class: `console`)*
- `disconnect` — instance *(class: `Session`)*
- `error` — module *(class: `console`)*
- `info` — module *(class: `console`)*
- `log` — module *(class: `console`)*
- `on` — instance *(class: `Session`)*
- `once` — instance *(class: `Session`)*
- `open` — module ⚠ **stub** — accepts port/host but binds no real WebSocket inspector endpoint; sessions are in-process fakes (#4916)
- `post` — instance *(class: `Session`)* ⚠ **stub** — only Runtime.enable and a canned Runtime.evaluate subset respond; every other protocol method throws Inspector error -32601 (#4916)
- `url` — module ⚠ **stub** — always undefined: Perry never exposes a real inspector endpoint (#4916)
- `waitForDebugger` — module ⚠ **stub** — returns immediately after open(); there is no debugger to wait for (#4916)
- `warn` — module *(class: `console`)*

### Properties

- `Network`
- `console`
- `default`

## `inspector/promises`

### Classes

- `Session`

### Methods

- `Session` — module
- `close` — module
- `connect` — instance *(class: `Session`)*
- `connectToMainThread` — instance *(class: `Session`)*
- `disconnect` — instance *(class: `Session`)*
- `on` — instance *(class: `Session`)*
- `once` — instance *(class: `Session`)*
- `open` — module ⚠ **stub** — accepts port/host but binds no real WebSocket inspector endpoint; sessions are in-process fakes (#4916)
- `post` — instance *(class: `Session`)*
- `url` — module ⚠ **stub** — always undefined: Perry never exposes a real inspector endpoint (#4916)
- `waitForDebugger` — module ⚠ **stub** — returns immediately after open(); there is no debugger to wait for (#4916)

### Properties

- `Network`
- `console`
- `default`

## `module`

### Classes

- `Module`
- `SourceMap`

### Methods

- `Module` — module
- `SourceMap` — module
- `_findPath` — module
- `_initPaths` — module
- `_load` — module
- `_nodeModulePaths` — module
- `_preloadModules` — module
- `_resolveFilename` — module
- `_resolveLookupPaths` — module
- `createRequire` — module
- `enableCompileCache` — module
- `findPackageJSON` — module
- `findSourceMap` — module
- `flushCompileCache` — module
- `getCompileCacheDir` — module
- `getSourceMapsSupport` — module
- `isBuiltin` — module
- `register` — module
- `registerHooks` — module
- `runMain` — module
- `setSourceMapsSupport` — module
- `stripTypeScriptTypes` — module
- `syncBuiltinESMExports` — module

### Properties

- `Module`
- `_cache`
- `_extensions`
- `_pathCache`
- `builtinModules`
- `constants`
- `default`
- `globalPaths`

## `net`

### Classes

- `BlockList`
- `Server`
- `Socket`
- `SocketAddress`
- `Stream`

### Methods

- `BlockList` — module
- `Server` — module
- `Socket` — module
- `SocketAddress` — module
- `Stream` — module
- `__set_dropMaxConnection` — instance *(class: `Server`)*
- `__set_maxConnections` — instance *(class: `Server`)*
- `_createServerHandle` — module
- `_normalizeArgs` — module
- `_readableState` — instance
- `_writableState` — instance
- `addAddress` — instance *(class: `BlockList`)*
- `addListener` — instance *(class: `Socket`)*
- `addListener` — instance *(class: `Server`)*
- `addRange` — instance *(class: `BlockList`)*
- `addSubnet` — instance *(class: `BlockList`)*
- `address` — instance *(class: `Socket`)*
- `address` — instance *(class: `SocketAddress`)*
- `address` — instance *(class: `Server`)*
- `autoSelectFamilyAttemptedAddresses` — instance *(class: `Socket`)*
- `bufferSize` — instance *(class: `Socket`)*
- `bytesRead` — instance *(class: `Socket`)*
- `bytesWritten` — instance *(class: `Socket`)*
- `check` — instance *(class: `BlockList`)*
- `close` — instance *(class: `Server`)*
- `connect` — module
- `connect` — instance *(class: `Socket`)*
- `connecting` — instance *(class: `Socket`)*
- `cork` — instance *(class: `Socket`)*
- `createConnection` — module
- `createServer` — module
- `destroy` — instance *(class: `Socket`)*
- `destroyed` — instance *(class: `Socket`)*
- `dropMaxConnection` — instance *(class: `Server`)*
- `end` — instance *(class: `Socket`)*
- `eventNames` — instance *(class: `Socket`)*
- `eventNames` — instance *(class: `Server`)*
- `exportKeyingMaterial` — instance *(class: `Socket`)*
- `family` — instance *(class: `SocketAddress`)*
- `flowlabel` — instance *(class: `SocketAddress`)*
- `fromJSON` — instance *(class: `BlockList`)*
- `getCertificate` — instance *(class: `Socket`)*
- `getCipher` — instance *(class: `Socket`)*
- `getConnections` — instance *(class: `Server`)*
- `getDefaultAutoSelectFamily` — module
- `getDefaultAutoSelectFamilyAttemptTimeout` — module
- `getEphemeralKeyInfo` — instance *(class: `Socket`)*
- `getFinished` — instance *(class: `Socket`)*
- `getPeerCertificate` — instance *(class: `Socket`)*
- `getPeerFinished` — instance *(class: `Socket`)*
- `getPeerX509Certificate` — instance *(class: `Socket`)*
- `getProtocol` — instance *(class: `Socket`)*
- `getSession` — instance *(class: `Socket`)*
- `getSharedSigalgs` — instance *(class: `Socket`)*
- `getTypeOfService` — instance *(class: `Socket`)*
- `getX509Certificate` — instance *(class: `Socket`)*
- `isBlockList` — module *(class: `BlockList`)*
- `isIP` — module
- `isIPv4` — module
- `isIPv6` — module
- `isSessionReused` — instance *(class: `Socket`)*
- `isSocketAddress` — module *(class: `SocketAddress`)*
- `listen` — instance *(class: `Server`)*
- `listenerCount` — instance *(class: `Socket`)*
- `listenerCount` — instance *(class: `Server`)*
- `listeners` — instance *(class: `Socket`)*
- `listeners` — instance *(class: `Server`)*
- `listening` — instance *(class: `Server`)*
- `localAddress` — instance *(class: `Socket`)*
- `localFamily` — instance *(class: `Socket`)*
- `localPort` — instance *(class: `Socket`)*
- `maxConnections` — instance *(class: `Server`)*
- `off` — instance *(class: `Socket`)*
- `off` — instance *(class: `Server`)*
- `on` — instance *(class: `Socket`)*
- `once` — instance *(class: `Socket`)*
- `once` — instance *(class: `Server`)*
- `parse` — module *(class: `SocketAddress`)*
- `pause` — instance *(class: `Socket`)*
- `pending` — instance *(class: `Socket`)*
- `pipe` — instance *(class: `Socket`)*
- `port` — instance *(class: `SocketAddress`)*
- `prependListener` — instance *(class: `Socket`)*
- `prependOnceListener` — instance *(class: `Socket`)*
- `rawListeners` — instance *(class: `Socket`)*
- `rawListeners` — instance *(class: `Server`)*
- `read` — instance *(class: `Socket`)*
- `readable` — instance
- `readableEnded` — instance
- `readyState` — instance *(class: `Socket`)*
- `ref` — instance *(class: `Socket`)*
- `remoteAddress` — instance *(class: `Socket`)*
- `remoteFamily` — instance *(class: `Socket`)*
- `remotePort` — instance *(class: `Socket`)*
- `removeAllListeners` — instance *(class: `Socket`)*
- `removeAllListeners` — instance *(class: `Server`)*
- `removeListener` — instance *(class: `Socket`)*
- `removeListener` — instance *(class: `Server`)*
- `resetAndDestroy` — instance *(class: `Socket`)*
- `resume` — instance *(class: `Socket`)*
- `rules` — instance *(class: `BlockList`)*
- `setDefaultAutoSelectFamily` — module
- `setDefaultAutoSelectFamilyAttemptTimeout` — module
- `setDefaultEncoding` — instance *(class: `Socket`)*
- `setEncoding` — instance *(class: `Socket`)*
- `setKeepAlive` — instance *(class: `Socket`)*
- `setKeyCert` — instance *(class: `Socket`)*
- `setMaxSendFragment` — instance *(class: `Socket`)*
- `setNoDelay` — instance *(class: `Socket`)*
- `setTimeout` — instance *(class: `Socket`)*
- `setTypeOfService` — instance *(class: `Socket`)*
- `timeout` — instance *(class: `Socket`)*
- `toJSON` — instance *(class: `BlockList`)*
- `uncork` — instance *(class: `Socket`)*
- `unpipe` — instance *(class: `Socket`)*
- `unref` — instance *(class: `Socket`)*
- `unshift` — instance *(class: `Socket`)*
- `upgradeToTLS` — instance *(class: `Socket`)*
- `writable` — instance
- `writableCorked` — instance *(class: `Socket`)*
- `writableEnded` — instance
- `write` — instance *(class: `Socket`)*

## `node-fetch`

### Classes

- `Blob`
- `FormData`
- `Headers`
- `Request`
- `Response`

### Methods

- `default` — module

## `node-pty`

### Methods

- `spawn` — module

### Properties

- `default`

## `os`

### Methods

- `arch` — module
- `availableParallelism` — module
- `cpus` — module
- `endianness` — module
- `freemem` — module
- `getPriority` — module
- `homedir` — module
- `hostname` — module
- `loadavg` — module
- `machine` — module
- `networkInterfaces` — module
- `platform` — module
- `release` — module
- `setPriority` — module
- `tmpdir` — module
- `totalmem` — module
- `type` — module
- `uptime` — module
- `userInfo` — module
- `version` — module

### Properties

- `EOL`
- `constants`
- `default`
- `devNull`

## `path`

### Methods

- `_makeLong` — module
- `basename` — module
- `dirname` — module
- `extname` — module
- `format` — module
- `isAbsolute` — module
- `join` — module
- `matchesGlob` — module
- `normalize` — module
- `parse` — module
- `relative` — module
- `resolve` — module
- `toNamespacedPath` — module

### Properties

- `default`
- `delimiter`
- `posix`
- `sep`
- `win32`

## `path/posix`

### Methods

- `_makeLong` — module
- `basename` — module
- `dirname` — module
- `extname` — module
- `format` — module
- `isAbsolute` — module
- `join` — module
- `matchesGlob` — module
- `normalize` — module
- `parse` — module
- `relative` — module
- `resolve` — module
- `toNamespacedPath` — module

### Properties

- `default`
- `delimiter`
- `posix`
- `sep`
- `win32`

## `path/win32`

### Methods

- `_makeLong` — module
- `basename` — module
- `dirname` — module
- `extname` — module
- `format` — module
- `isAbsolute` — module
- `join` — module
- `matchesGlob` — module
- `normalize` — module
- `parse` — module
- `relative` — module
- `resolve` — module
- `toNamespacedPath` — module

### Properties

- `default`
- `delimiter`
- `posix`
- `sep`
- `win32`

## `perf_hooks`

### Classes

- `Performance`
- `PerformanceEntry`
- `PerformanceMark`
- `PerformanceMeasure`
- `PerformanceObserver`
- `PerformanceObserverEntryList`
- `PerformanceResourceTiming`

### Methods

- `createHistogram` — module
- `disconnect` — instance *(class: `PerformanceObserver`)*
- `eventLoopUtilization` — module
- `monitorEventLoopDelay` — module
- `observe` — instance *(class: `PerformanceObserver`)*
- `takeRecords` — instance *(class: `PerformanceObserver`)*
- `timerify` — module

### Properties

- `constants`
- `default`
- `performance`

## `perry`

### Methods

- `embeddedFiles` — module
- `readEmbedded` — module

### Properties

- `isStandaloneExecutable`

## `perry/ads`

### Methods

- `js_ads_banner_create` — module
- `js_ads_banner_destroy` — module
- `js_ads_interstitial_load` — module
- `js_ads_interstitial_show` — module
- `js_ads_request_consent` — module
- `js_ads_rewarded_load` — module
- `js_ads_rewarded_show` — module

## `perry/audio`

### Methods

- `createBus` — module
- `crossfade` — module
- `destroyBus` — module
- `fadeIn` — module
- `fadeOut` — module
- `getDuration` — module
- `getPosition` — module
- `isPlaying` — module
- `loadSound` — module
- `loadSoundPcm` — module
- `muteBus` — module
- `onEnded` — module
- `onLoaded` — module
- `pause` — module
- `play` — module
- `resume` — module
- `resumeAll` — module
- `setLowpass` — module
- `setMasterVolume` — module
- `setPan` — module
- `setRate` — module
- `setVolume` — module
- `soloBus` — module
- `stop` — module
- `suspend` — module
- `unload` — module

## `perry/background`

### Methods

- `cancel` — module
- `registerTask` — module
- `schedule` — module

## `perry/component`

### Methods

- `callComponent` — module
- `callComponentImport` — module
- `closeComponentHttpServer` — module
- `createComponentHostResource` — module
- `createComponentHttpServer` — module
- `createComponentResource` — module
- `disposeComponent` — module
- `getComponentHostResourceValue` — module
- `getComponentResourceValue` — module
- `handleComponentHttpRequest` — module
- `loadComponent` — module
- `registerComponentExports` — module
- `runComponentCommand` — module

## `perry/compose`

### Methods

- `config` — module
- `down` — module
- `exec` — module
- `logs` — module
- `ps` — module
- `restart` — module
- `start` — module
- `stop` — module
- `up` — module

## `perry/container`

### Methods

- `composeUp` — module
- `create` — module
- `detectBackend` — module
- `downAll` — module
- `downByProject` — module
- `exec` — module
- `getAvailableBackends` — module
- `getBackend` — module
- `getBackendPriority` — module
- `inspect` — module
- `list` — module
- `listImages` — module
- `logs` — module
- `pullImage` — module
- `remove` — module
- `removeIfExists` — module
- `removeImage` — module
- `run` — module
- `selectBackendFor` — module
- `setBackend` — module
- `setBackends` — module
- `start` — module
- `stop` — module

## `perry/container-compose`

### Methods

- `config` — module
- `down` — module
- `exec` — module
- `logs` — module
- `ps` — module
- `restart` — module
- `start` — module
- `stop` — module
- `up` — module

## `perry/gc`

### Methods

- `collect` — module
- `idleHint` — module
- `minor` — module

## `perry/i18n`

### Methods

- `Currency` — module
- `FormatNumber` — module
- `FormatTime` — module
- `LongDate` — module
- `Percent` — module
- `Raw` — module
- `ShortDate` — module
- `t` — module

## `perry/ios`

### Methods

- `createLanguageModelSession` — module
- `destroyLanguageModelSession` — module
- `foundationModelAvailability` — module
- `getLayoutEnvironment` — module
- `offLayoutChange` — module
- `onLayoutChange` — module
- `respond` — module

## `perry/media`

### Methods

- `createPlayer` — module
- `destroy` — module
- `getCurrentTime` — module
- `getDuration` — module
- `getState` — module
- `isPlaying` — module
- `onStateChange` — module
- `onTimeUpdate` — module
- `pause` — module
- `play` — module
- `seek` — module
- `setNowPlaying` — module
- `setRate` — module
- `setVolume` — module
- `stop` — module

## `perry/native`

### Methods

- `alignof` — module *(intrinsic)*
- `f32` — module
- `f64` — module
- `i16` — module
- `i32` — module
- `i64` — module
- `i8` — module
- `isize` — module
- `offsetof` — module *(intrinsic)*
- `sizeof` — module *(intrinsic)*
- `u16` — module
- `u32` — module
- `u64` — module
- `u8` — module
- `usize` — module

### Properties

- `NativeArena`

## `perry/plugin`

### Classes

- `PluginApi`

### Methods

- `discoverPlugins` — module
- `emitEvent` — module
- `emitHook` — module
- `initPlugins` — module
- `invokeTool` — module
- `listHooks` — module
- `listPlugins` — module
- `listTools` — module
- `loadPlugin` — module
- `pluginCount` — module
- `setPluginConfig` — module
- `unloadPlugin` — module

## `perry/system`

### Methods

- `appGetLaunchUrl` — module
- `appGroupDelete` — module
- `appGroupGet` — module
- `appGroupSet` — module
- `appOnOpenUrl` — module
- `audioGetLevel` — module
- `audioGetPeak` — module
- `audioGetWaveform` — module
- `audioRegisterCallback` — module
- `audioSetOutputFilename` — module
- `audioStart` — module
- `audioStartRecording` — module
- `audioStop` — module
- `audioStopRecording` — module
- `audioUnregisterCallback` — module
- `geolocationGetCurrent` — module
- `geolocationRequestPermission` — module
- `geolocationStopWatch` — module
- `geolocationWatch` — module
- `getAppBuildNumber` — module
- `getAppIcon` — module
- `getAppVersion` — module
- `getBundleId` — module
- `getDeviceIdiom` — module
- `getDeviceModel` — module
- `getLocale` — module
- `getOSVersion` — module
- `getSafeAreaInsets` — module
- `hapticPlay` — module
- `imagePickerPick` — module
- `isDarkMode` — module
- `keychainDelete` — module
- `keychainGet` — module
- `keychainSave` — module
- `networkGetStatus` — module
- `networkOnChange` — module
- `networkStopOnChange` — module
- `notificationCancel` — module
- `notificationOnBackgroundReceive` — module
- `notificationOnReceive` — module
- `notificationOnTap` — module
- `notificationRegisterRemote` — module
- `notificationSchedule` — module
- `notificationSend` — module
- `openURL` — module
- `preferencesGet` — module
- `preferencesSet` — module
- `shareText` — module
- `shareUrl` — module
- `takeScreenshot` — module

## `perry/thread`

### Methods

- `parallelFilter` — module
- `parallelMap` — module
- `spawn` — module

## `perry/tools`

### Methods

- `appIntent` — module
- `dispatch` — module
- `param` — module
- `tool` — module

## `perry/tui`

### Methods

- `AnimatedSpinner` — module
- `Box` — module
- `Input` — module
- `InputAt` — module
- `List` — module
- `ProgressBar` — module
- `Select` — module
- `Spacer` — module
- `Spinner` — module
- `Table` — module
- `Tabs` — module
- `Text` — module
- `TextArea` — module
- `TextStyled` — module
- `boxSetAlignItems` — module
- `boxSetFlexBasis` — module
- `boxSetFlexBasisPct` — module
- `boxSetFlexDirection` — module
- `boxSetFlexGrow` — module
- `boxSetFlexShrink` — module
- `boxSetGap` — module
- `boxSetHeight` — module
- `boxSetHeightPct` — module
- `boxSetJustifyContent` — module
- `boxSetPadding` — module
- `boxSetPaddingEach` — module
- `boxSetWidth` — module
- `boxSetWidthPct` — module
- `columns` — instance *(class: `TuiStdout`)*
- `enter` — module
- `exit` — module
- `exit` — instance *(class: `TuiApp`)*
- `focus` — module
- `focus` — instance *(class: `FocusManager`)*
- `focusNext` — module
- `focusNext` — instance *(class: `FocusManager`)*
- `focusPrevious` — module
- `focusPrevious` — instance *(class: `FocusManager`)*
- `get` — instance *(class: `State`)*
- `get` — instance *(class: `RefBox`)*
- `render` — module
- `rows` — instance *(class: `TuiStdout`)*
- `run` — module
- `set` — instance *(class: `State`)*
- `set` — instance *(class: `RefBox`)*
- `state` — module
- `useApp` — module
- `useEffect` — module
- `useFocus` — module
- `useFocusManager` — module
- `useInput` — module
- `useInputBytes` — module
- `useMemo` — module
- `useRef` — module
- `useState` — module
- `useStateSet` — module
- `useStateTuple` — module
- `useStdout` — module
- `waitUntilExit` — module
- `waitUntilExit` — instance *(class: `TuiApp`)*
- `write` — instance *(class: `TuiStdout`)*

## `perry/ui`

### Methods

- `AdBanner` — module
- `App` — module
- `AttributedText` — module
- `BloomView` — module
- `BottomNavigation` — module
- `Button` — module
- `Calendar` — module
- `CameraView` — module
- `Canvas` — module
- `Chart` — module
- `Combobox` — module
- `DatePicker` — module
- `Disclosure` — module
- `Divider` — module
- `ForEach` — module
- `HStack` — module
- `HStackWithInsets` — module
- `Image` — module
- `ImageFile` — module
- `ImageGallery` — module
- `ImageSymbol` — module
- `Label` — module
- `LazyVStack` — module
- `Link` — module
- `MapView` — module
- `NavStack` — module
- `PdfView` — module
- `Picker` — module
- `ProgressView` — module
- `RadioGroup` — module
- `RichTextEditor` — module
- `ScrollView` — module
- `Section` — module
- `SecureField` — module
- `Slider` — module
- `Spacer` — module
- `SplitView` — module
- `State` — module
- `TabBar` — module
- `Table` — module
- `Text` — module
- `TextArea` — module
- `TextField` — module
- `Toggle` — module
- `TreeNode` — module
- `TreeView` — module
- `VStack` — module
- `VStackWithInsets` — module
- `WebView` — module
- `WheelPicker` — module
- `Window` — module
- `ZStack` — module
- `accessibilityAnnounce` — module
- `addKeyboardShortcut` — module
- `alert` — module
- `alertWithButtons` — module
- `appSetActivationPolicy` — module
- `appSetMaxSize` — module
- `appSetMinSize` — module
- `appSetTimer` — module
- `attributedTextAppend` — module
- `attributedTextClear` — module
- `bloomViewGetHwnd` — module
- `bloomViewGetNativeHandle` — module
- `blur` — module
- `bottomNavAddItem` — module
- `bottomNavSetBadge` — module
- `bottomNavSetSelected` — module
- `bottomNavSetTintColor` — module
- `bottomNavSetUnselectedTintColor` — module
- `buttonSetBordered` — module
- `buttonSetContentTintColor` — module
- `buttonSetDynamicContentTintColor` — module
- `buttonSetFontFamily` — module
- `buttonSetImage` — module
- `buttonSetImagePosition` — module
- `buttonSetTextColor` — module
- `buttonSetTitle` — module
- `calendarGetSelectedDate` — module
- `calendarSetDate` — module
- `cameraFreeze` — module
- `cameraRegisterFrameCallback` — module
- `cameraSampleColor` — module
- `cameraSetOnTap` — module
- `cameraStart` — module
- `cameraStop` — module
- `cameraUnfreeze` — module
- `cameraUnregisterFrameCallback` — module
- `cancelFrame` — module
- `chartAddDataPoint` — module
- `chartClearData` — module
- `chartReload` — module
- `chartSetTitle` — module
- `clipboardRead` — module
- `clipboardWrite` — module
- `comboboxAddItem` — module
- `comboboxGetValue` — module
- `comboboxSetValue` — module
- `commandPaletteClear` — module
- `commandPaletteHide` — module
- `commandPaletteRegister` — module
- `commandPaletteShow` — module
- `commandPaletteUnregister` — module
- `currentModifiers` — module
- `datePickerGetSelectedDate` — module
- `datePickerSetDate` — module
- `embedNSView` — module
- `focus` — module
- `frameSplitAddChild` — module
- `frameSplitCreate` — module
- `imageGalleryAddImage` — module
- `imageGallerySetIndex` — module
- `imageSetSize` — module
- `imageSetTint` — module
- `isKeyDown` — module
- `lazyvstackEndRefreshing` — module
- `lazyvstackSetRefreshControl` — module
- `lazyvstackSetRowHeight` — module
- `lazyvstackSetScrollEndCallback` — module
- `lazyvstackUpdate` — module
- `loadImage` — module
- `mapViewAddPin` — module
- `mapViewClearPins` — module
- `mapViewSetMapType` — module
- `mapViewSetRegion` — module
- `menuAddItem` — module
- `menuAddItemWithShortcut` — module
- `menuAddSeparator` — module
- `menuAddStandardAction` — module
- `menuAddSubmenu` — module
- `menuBarAddMenu` — module
- `menuBarAttach` — module
- `menuBarCreate` — module
- `menuClear` — module
- `menuCreate` — module
- `navstackPop` — module
- `navstackPush` — module
- `onActivate` — module
- `onAppKeyDown` — module
- `onAppKeyUp` — module
- `onBackPressed` — module
- `onFrame` — module
- `onKeyDown` — module
- `onKeyUp` — module
- `onPointerDelta` — module
- `onPointerLockLost` — module
- `onTerminate` — module
- `openFileDialog` — module
- `openFileDialogData` — module
- `openFolderDialog` — module
- `pdfViewGetCurrentPage` — module
- `pdfViewGetPageCount` — module
- `pdfViewGoToPage` — module
- `pdfViewLoadFile` — module
- `pdfViewSetScale` — module
- `pickerAddItem` — module
- `pickerGetSelected` — module
- `pickerSetSelected` — module
- `pollOpenFile` — module
- `progressviewSetValue` — module
- `radioGroupAddItem` — module
- `radioGroupGetSelected` — module
- `radioGroupSetSelected` — module
- `registerGlobalHotkey` — module
- `richTextGetHtml` — module
- `richTextGetString` — module
- `richTextSetHtml` — module
- `richTextSetString` — module
- `richTextToggleBold` — module
- `richTextToggleItalic` — module
- `richTextToggleUnderline` — module
- `routerCurrentPath` — module
- `routerNavigate` — module
- `routerOnChange` — module
- `saveFileDialog` — module
- `scrollViewEndRefreshing` — module
- `scrollViewGetOffset` — module
- `scrollViewScrollTo` — module
- `scrollViewSetChild` — module
- `scrollViewSetOffset` — module
- `scrollViewSetRefreshControl` — module
- `scrollViewSetScrollEndCallback` — module
- `scrollviewEndRefreshing` — module
- `scrollviewGetOffset` — module
- `scrollviewScrollTo` — module
- `scrollviewSetChild` — module
- `scrollviewSetOffset` — module
- `scrollviewSetRefreshControl` — module
- `scrollviewSetScrollEndCallback` — module
- `setCornerRadius` — module
- `setPadding` — module
- `setText` — module
- `sheetCreate` — module
- `sheetDismiss` — module
- `sheetPresent` — module
- `showToast` — module
- `splitViewAddChild` — module
- `stackSetAlignment` — module
- `stackSetDetachesHidden` — module
- `stackSetDistribution` — module
- `stateBindSlider` — module
- `stateBindTextNumeric` — module
- `stateBindTextfield` — module
- `stateBindToggle` — module
- `stateBindVisibility` — module
- `stateCreate` — module
- `stateGet` — module
- `stateOnChange` — module
- `stateSet` — module
- `tabbarAddTab` — module
- `tabbarSetSelected` — module
- `tableGetFilterText` — module
- `tableGetSelectedRow` — module
- `tableGetSelectedRowAt` — module
- `tableGetSelectedRowsCount` — module
- `tableSetAllowsMultipleSelection` — module
- `tableSetColumnHeader` — module
- `tableSetColumnWidth` — module
- `tableSetFilterText` — module
- `tableSetOnRowSelect` — module
- `tableSetOnSortChange` — module
- `tableUpdateRowCount` — module
- `textSetColor` — module
- `textSetDecoration` — module
- `textSetDynamicColor` — module
- `textSetFontFamily` — module
- `textSetFontSize` — module
- `textSetFontWeight` — module
- `textSetLetterSpacing` — module
- `textSetLineHeight` — module
- `textSetNumberOfLines` — module
- `textSetSelectable` — module
- `textSetString` — module
- `textSetTextAlignment` — module
- `textSetTruncationMode` — module
- `textSetWraps` — module
- `textareaGetString` — module
- `textareaSetString` — module
- `textfieldBlurAll` — module
- `textfieldFocus` — module
- `textfieldGetSelectionEnd` — module
- `textfieldGetSelectionStart` — module
- `textfieldGetString` — module
- `textfieldSetBackgroundColor` — module
- `textfieldSetBorderless` — module
- `textfieldSetFontSize` — module
- `textfieldSetInputType` — module
- `textfieldSetNextKeyView` — module
- `textfieldSetOnFocus` — module
- `textfieldSetOnSubmit` — module
- `textfieldSetSelectionRange` — module
- `textfieldSetString` — module
- `textfieldSetTextColor` — module
- `toggleSetState` — module
- `toolbarAddItem` — module
- `toolbarAttach` — module
- `toolbarCreate` — module
- `trayAttachMenu` — module
- `trayCreate` — module
- `trayDestroy` — module
- `trayOnClick` — module
- `traySetIcon` — module
- `traySetTooltip` — module
- `treeNodeAddChild` — module
- `treeViewCollapseAll` — module
- `treeViewExpandAll` — module
- `treeViewGetSelectedId` — module
- `unlockPointer` — module
- `webviewCanGoBack` — module
- `webviewClearCookies` — module
- `webviewCreate` — module
- `webviewEvaluateJs` — module
- `webviewGoBack` — module
- `webviewGoForward` — module
- `webviewLoadUrl` — module
- `webviewReload` — module
- `webviewSetAllowedDomains` — module
- `webviewSetEphemeral` — module
- `webviewSetOnError` — module
- `webviewSetOnLoaded` — module
- `webviewSetOnShouldNavigate` — module
- `webviewSetUserAgent` — module
- `wheelPickerAddItem` — module
- `wheelPickerGetSelected` — module
- `wheelPickerSetSelected` — module
- `widgetAddChild` — module
- `widgetAddChildAt` — module
- `widgetAddOverlay` — module
- `widgetAnimateOpacity` — module
- `widgetAnimatePosition` — module
- `widgetClearChildren` — module
- `widgetLockPointer` — module
- `widgetMatchParentHeight` — module
- `widgetMatchParentWidth` — module
- `widgetOnDrop` — module
- `widgetRemoveChild` — module
- `widgetReorderChild` — module
- `widgetSetAccessibilityHidden` — module
- `widgetSetAccessibilityHint` — module
- `widgetSetAccessibilityIdentifier` — module
- `widgetSetAccessibilityLabel` — module
- `widgetSetAccessibilityRole` — module
- `widgetSetAccessibilityValue` — module
- `widgetSetBackgroundColor` — module
- `widgetSetBackgroundGradient` — module
- `widgetSetBorderColor` — module
- `widgetSetBorderWidth` — module
- `widgetSetContextMenu` — module
- `widgetSetControlSize` — module
- `widgetSetDragFile` — module
- `widgetSetDragText` — module
- `widgetSetDragUrl` — module
- `widgetSetDynamicBackgroundColor` — module
- `widgetSetDynamicBorderColor` — module
- `widgetSetEdgeInsets` — module
- `widgetSetEnabled` — module
- `widgetSetHeight` — module
- `widgetSetHidden` — module
- `widgetSetHugging` — module
- `widgetSetMaxWidth` — module
- `widgetSetOnClick` — module
- `widgetSetOnDoubleClick` — module
- `widgetSetOnHover` — module
- `widgetSetOnMouseDown` — module
- `widgetSetOnMouseMove` — module
- `widgetSetOnMouseUp` — module
- `widgetSetOnResize` — module
- `widgetSetOnWheel` — module
- `widgetSetOpacity` — module
- `widgetSetOverlayFrame` — module
- `widgetSetRichTooltip` — module
- `widgetSetShadow` — module
- `widgetSetTooltip` — module
- `widgetSetWidth` — module

## `perry/updater`

### Methods

- `checkForUpdate` — module
- `clearSentinel` — module
- `compareVersions` — module
- `computeFileSha256` — module
- `embeddedCheckHeaders` — module
- `embeddedCheckUrl` — module
- `embeddedRefreshDue` — module
- `getBackupPath` — module
- `getEmbeddedConfig` — module
- `getExePath` — module
- `getSentinelPath` — module
- `initUpdater` — module
- `installUpdate` — module
- `markHealthy` — module
- `performRollback` — module
- `readSentinel` — module
- `recordEmbeddedResponse` — module
- `relaunch` — module
- `verifyHash` — module
- `verifySignature` — module
- `verifySignatureV2` — module
- `writeSentinel` — module

## `perry/widget`

### Methods

- `Widget` — module

## `perry/workloads`

### Methods

- `graph` — module
- `inspectGraph` — module
- `node` — module
- `runGraph` — module

### Properties

- `policy`
- `runtime`

## `perry/yoga`

### Methods

- `calculateLayout` — module
- `childCount` — module
- `getComputed` — module
- `getComputedEdge` — module
- `insertChild` — module
- `nodeFree` — module
- `nodeNew` — module
- `removeChild` — module
- `setEdge` — module
- `setEnum` — module
- `setGap` — module
- `setMeasureFunc` — module
- `setNumber` — module
- `unsetMeasureFunc` — module

## `process`

### Methods

- `_debugEnd` — module
- `_debugProcess` — module
- `_fatalException` — module
- `_getActiveHandles` — module
- `_getActiveRequests` — module
- `_kill` — module
- `_linkedBinding` — module
- `_rawDebug` — module
- `_startProfilerIdleNotifier` — module
- `_stopProfilerIdleNotifier` — module
- `_tickCallback` — module
- `abort` — module
- `addUncaughtExceptionCaptureCallback` — module
- `availableMemory` — module
- `binding` — module
- `chdir` — module
- `constrainedMemory` — module
- `cpuUsage` — module
- `cwd` — module
- `dlopen` — module
- `emitWarning` — module
- `execve` — module
- `exit` — module
- `getActiveResourcesInfo` — module
- `getBuiltinModule` — module
- `getegid` — module
- `geteuid` — module
- `getgid` — module
- `getgroups` — module
- `getuid` — module
- `hasUncaughtExceptionCaptureCallback` — module
- `hrtime` — module
- `initgroups` — module
- `kill` — module
- `loadEnvFile` — module
- `memoryUsage` — module
- `nextTick` — module
- `openStdin` — module
- `reallyExit` — module
- `ref` — module
- `resourceUsage` — module
- `setSourceMapsEnabled` — module
- `setSourceMapsEnabled` — module
- `setUncaughtExceptionCaptureCallback` — module
- `setegid` — module
- `seteuid` — module
- `setgid` — module
- `setgroups` — module
- `setuid` — module
- `sourceMapsEnabled` — module
- `sourceMapsEnabled` — module
- `threadCpuUsage` — module
- `umask` — module
- `unref` — module
- `uptime` — module

### Properties

- `_eval`
- `_events`
- `_eventsCount`
- `_exiting`
- `_maxListeners`
- `_preload_modules`
- `allowedNodeEnvironmentFlags`
- `arch`
- `argv`
- `argv0`
- `config`
- `debugPort`
- `domain`
- `env`
- `execArgv`
- `execPath`
- `features`
- `finalization`
- `moduleLoadList`
- `permission`
- `pid`
- `platform`
- `ppid`
- `release`
- `report`
- `stderr`
- `stdin`
- `stdout`
- `title`
- `version`
- `versions`

## `punycode`

### Methods

- `decode` — module
- `encode` — module
- `toASCII` — module
- `toUnicode` — module

### Properties

- `default`
- `ucs2`
- `version`

## `querystring`

### Methods

- `decode` — module
- `encode` — module
- `escape` — module
- `parse` — module
- `stringify` — module
- `unescape` — module
- `unescapeBuffer` — module

### Properties

- `default`

## `readline`

### Classes

- `Interface`

### Methods

- `addListener` — instance
- `clearLine` — module
- `clearScreenDown` — module
- `close` — instance
- `createInterface` — module
- `cursorTo` — module
- `emit` — instance
- `emitKeypressEvents` — module
- `eventNames` — instance
- `getCursorPos` — instance
- `getMaxListeners` — instance
- `getPrompt` — instance
- `iterator` — instance
- `line` — instance
- `listenerCount` — instance
- `listeners` — instance
- `moveCursor` — module
- `off` — instance
- `on` — instance
- `once` — instance
- `pause` — instance
- `prependListener` — instance
- `prependOnceListener` — instance
- `prompt` — instance
- `question` — instance
- `rawListeners` — instance
- `removeAllListeners` — instance
- `removeListener` — instance
- `resume` — instance
- `setMaxListeners` — instance
- `setPrompt` — instance
- `terminal` — instance
- `write` — instance

### Properties

- `promises`

## `readline/promises`

### Classes

- `Interface`
- `Readline`

### Methods

- `close` — instance
- `createInterface` — module
- `question` — instance

## `repl`

### Classes

- `REPLServer`
- `Recoverable`

### Methods

- `REPLServer` — module ⚠ **stub** — REPLServer shape only: never reads the input stream, and .write() evaluates just numeric literals, context lookups, and a single '+'; no real JS eval loop (#4916)
- `Recoverable` — module
- `addListener` — instance *(class: `REPLServer`)*
- `clearBufferedCommand` — instance *(class: `REPLServer`)*
- `defineCommand` — instance *(class: `REPLServer`)*
- `displayPrompt` — instance *(class: `REPLServer`)*
- `emit` — instance *(class: `REPLServer`)*
- `on` — instance *(class: `REPLServer`)*
- `once` — instance *(class: `REPLServer`)*
- `setupHistory` — instance *(class: `REPLServer`)*
- `start` — module ⚠ **stub** — REPLServer shape only: never reads the input stream, and .write() evaluates just numeric literals, context lookups, and a single '+'; no real JS eval loop (#4916)
- `write` — instance *(class: `REPLServer`)*

### Properties

- `REPL_MODE_SLOPPY`
- `REPL_MODE_STRICT`
- `builtinModules`
- `default`

## `sea`

### Methods

- `getAsset` — module
- `getAssetAsBlob` — module
- `getAssetKeys` — module
- `getRawAsset` — module
- `isSea` — module

### Properties

- `default`

## `sharp`

### Methods

- `autoOrient` — instance
- `avif` — instance
- `blur` — instance
- `composite` — instance
- `default` — module
- `extend` — instance
- `extract` — instance
- `flip` — instance
- `flop` — instance
- `grayscale` — instance
- `height` — instance
- `jpeg` — instance
- `metadata` — instance
- `png` — instance
- `resize` — instance
- `rotate` — instance
- `sharp` — module
- `sharpen` — instance
- `toBuffer` — instance
- `toFile` — instance
- `trim` — instance
- `webp` — instance
- `width` — instance

## `sqlite`

### Classes

- `Database`
- `DatabaseSync`
- `Session`
- `Statement`
- `StatementSync`

### Methods

- `@@__perry_wk_dispose` — instance
- `Database` — module
- `DatabaseSync` — module
- `Session` — module
- `Statement` — module
- `StatementSync` — module
- `__perry_dispose__` — instance
- `aggregate` — instance *(class: `DatabaseSync`)*
- `all` — instance *(class: `SQLTagStore`)*
- `all` — instance
- `applyChangeset` — instance
- `backup` — module
- `capacity` — instance *(class: `SQLTagStore`)*
- `changeset` — instance
- `clear` — instance *(class: `SQLTagStore`)*
- `close` — instance
- `columns` — instance
- `createSession` — instance
- `createTagStore` — instance *(class: `DatabaseSync`)*
- `db` — instance *(class: `SQLTagStore`)*
- `deserialize` — instance
- `enableDefensive` — instance *(class: `DatabaseSync`)*
- `enableLoadExtension` — instance
- `exec` — instance
- `expandedSQL` — instance
- `function` — instance *(class: `DatabaseSync`)*
- `get` — instance *(class: `SQLTagStore`)*
- `get` — instance
- `isOpen` — instance
- `isTransaction` — instance
- `iterate` — instance *(class: `SQLTagStore`)*
- `iterate` — instance
- `limits` — instance
- `loadExtension` — instance
- `location` — instance
- `open` — instance
- `patchset` — instance
- `prepare` — instance
- `run` — instance *(class: `SQLTagStore`)*
- `run` — instance
- `serialize` — instance
- `setAllowBareNamedParameters` — instance
- `setAllowUnknownNamedParameters` — instance
- `setAuthorizer` — instance *(class: `DatabaseSync`)*
- `setReadBigInts` — instance
- `setReturnArrays` — instance
- `size` — instance *(class: `SQLTagStore`)*
- `sourceSQL` — instance

### Properties

- `constants`

## `stream`

### Classes

- `Duplex`
- `PassThrough`
- `Readable`
- `Stream`
- `Transform`
- `Writable`

### Methods

- `_isArrayBufferView` — module
- `_isUint8Array` — module
- `_uint8ArrayToBuffer` — module
- `addAbortSignal` — module
- `addListener` — instance
- `allowHalfOpen` — instance
- `closed` — instance
- `compose` — module
- `cork` — instance
- `default` — module
- `destroy` — instance
- `destroyed` — instance
- `duplexPair` — module
- `emit` — instance
- `end` — instance
- `errored` — instance
- `eventNames` — instance
- `finished` — module
- `getDefaultHighWaterMark` — module
- `getMaxListeners` — instance
- `isDestroyed` — module
- `isDisturbed` — module
- `isErrored` — module
- `isPaused` — instance
- `isReadable` — module
- `isWritable` — module
- `listenerCount` — instance
- `listeners` — instance
- `off` — instance
- `on` — instance
- `once` — instance
- `pause` — instance
- `pipe` — instance
- `pipeline` — module
- `prependListener` — instance
- `prependOnceListener` — instance
- `push` — instance
- `rawListeners` — instance
- `read` — instance
- `readable` — instance
- `readableAborted` — instance
- `readableDidRead` — instance
- `readableEncoding` — instance
- `readableEnded` — instance
- `readableFlowing` — instance
- `readableHighWaterMark` — instance
- `readableLength` — instance
- `readableObjectMode` — instance
- `removeAllListeners` — instance
- `removeListener` — instance
- `resume` — instance
- `setDefaultHighWaterMark` — module
- `setEncoding` — instance
- `setMaxListeners` — instance
- `uncork` — instance
- `unpipe` — instance
- `unshift` — instance
- `writable` — instance
- `writableCorked` — instance
- `writableEnded` — instance
- `writableFinished` — instance
- `writableHighWaterMark` — instance
- `writableLength` — instance
- `writableNeedDrain` — instance
- `writableObjectMode` — instance
- `write` — instance

### Properties

- `promises`
- `promises`

## `stream/consumers`

### Methods

- `arrayBuffer` — module
- `blob` — module
- `buffer` — module
- `bytes` — module
- `json` — module
- `text` — module

### Properties

- `default`

## `stream/promises`

### Methods

- `finished` — module
- `finished` — module
- `pipeline` — module
- `pipeline` — module

## `stream/web`

### Classes

- `ByteLengthQueuingStrategy`
- `CompressionStream`
- `CountQueuingStrategy`
- `DecompressionStream`
- `ReadableByteStreamController`
- `ReadableStream`
- `ReadableStreamBYOBReader`
- `ReadableStreamBYOBRequest`
- `ReadableStreamDefaultController`
- `ReadableStreamDefaultReader`
- `TextDecoderStream`
- `TextEncoderStream`
- `TransformStream`
- `TransformStreamDefaultController`
- `WritableStream`
- `WritableStreamDefaultController`
- `WritableStreamDefaultWriter`

### Properties

- `default`

## `streams`

### Classes

- `ByteLengthQueuingStrategy`
- `CountQueuingStrategy`
- `DecompressionStream`
- `ReadableStream`
- `TextDecoder`
- `TextEncoder`
- `TransformStream`
- `WritableStream`

## `string_decoder`

### Classes

- `StringDecoder`

### Methods

- `end` — instance *(class: `StringDecoder`)*
- `write` — instance *(class: `StringDecoder`)*

## `sys`

### Classes

- `MIMEParams`
- `MIMEType`
- `TextDecoder`
- `TextEncoder`

### Methods

- `MIMEParams` — module
- `MIMEType` — module
- `_errnoException` — module
- `_exceptionWithHostPort` — module
- `_extend` — module
- `aborted` — module
- `callbackify` — module
- `convertProcessSignalToExitCode` — module
- `debug` — module
- `debuglog` — module
- `deprecate` — module
- `diff` — module
- `format` — module
- `formatWithOptions` — module
- `getCallSites` — module
- `getSystemErrorMap` — module
- `getSystemErrorMessage` — module
- `getSystemErrorName` — module
- `inherits` — module
- `inspect` — module
- `isArray` — module
- `isDeepStrictEqual` — module
- `parseArgs` — module
- `parseEnv` — module
- `promisify` — module
- `setTraceSigInt` — module
- `stripVTControlCharacters` — module
- `styleText` — module
- `toUSVString` — module
- `transferableAbortController` — module
- `transferableAbortSignal` — module

### Properties

- `default`
- `types`

## `test`

### Methods

- `after` — module
- `afterEach` — module
- `before` — module
- `beforeEach` — module
- `default` — module
- `describe` — module
- `enable` — module *(class: `timers`)*
- `expectFailure` — module
- `fn` — module *(class: `mock`)*
- `getter` — module *(class: `mock`)*
- `it` — module
- `method` — module *(class: `mock`)*
- `only` — module
- `property` — module *(class: `mock`)*
- `reset` — module *(class: `mock`)*
- `restoreAll` — module *(class: `mock`)*
- `run` — module
- `runAll` — module *(class: `timers`)*
- `setDefaultSnapshotSerializers` — module *(class: `snapshot`)*
- `setResolveSnapshotPath` — module *(class: `snapshot`)*
- `setTime` — module *(class: `timers`)*
- `setter` — module *(class: `mock`)*
- `skip` — module
- `suite` — module
- `test` — module
- `tick` — module *(class: `timers`)*
- `todo` — module

### Properties

- `assert`
- `mock`
- `snapshot`

## `test/reporters`

### Methods

- `dot` — module
- `junit` — module
- `lcov` — module
- `spec` — module
- `tap` — module

### Properties

- `default`

## `timers`

### Methods

- `clearImmediate` — module
- `clearInterval` — module
- `clearTimeout` — module
- `setImmediate` — module
- `setInterval` — module
- `setTimeout` — module

### Properties

- `promises`

## `timers/promises`

### Methods

- `setImmediate` — module
- `setInterval` — module
- `setTimeout` — module

### Properties

- `scheduler`

## `tls`

### Classes

- `SecureContext`

### Methods

- `SecureContext` — module
- `Server` — module
- `TLSSocket` — module
- `addListener` — instance *(class: `Server`)*
- `address` — instance *(class: `Server`)*
- `checkServerIdentity` — module
- `close` — instance *(class: `Server`)*
- `connect` — module
- `convertALPNProtocols` — module
- `createSecureContext` — module
- `createServer` — module
- `eventNames` — instance *(class: `Server`)*
- `getCACertificates` — module
- `getCertificateCompressionAlgorithms` — module
- `getCiphers` — module
- `getTicketKeys` — instance *(class: `Server`)*
- `listen` — instance *(class: `Server`)*
- `listenerCount` — instance *(class: `Server`)*
- `off` — instance *(class: `Server`)*
- `on` — instance *(class: `Server`)*
- `once` — instance *(class: `Server`)*
- `removeAllListeners` — instance *(class: `Server`)*
- `removeListener` — instance *(class: `Server`)*
- `setDefaultCACertificates` — module
- `setSecureContext` — instance *(class: `Server`)*
- `setTicketKeys` — instance *(class: `Server`)*

### Properties

- `CLIENT_RENEG_LIMIT`
- `CLIENT_RENEG_WINDOW`
- `DEFAULT_CIPHERS`
- `DEFAULT_ECDH_CURVE`
- `DEFAULT_MAX_VERSION`
- `DEFAULT_MIN_VERSION`
- `rootCertificates`

## `trace_events`

### Methods

- `createTracing` — module
- `getEnabledCategories` — module

### Properties

- `default`

## `tty`

### Classes

- `ReadStream`
- `WriteStream`

### Methods

- `ReadStream` — module
- `WriteStream` — module
- `_refreshSize` — instance *(class: `WriteStream`)*
- `addListener` — instance *(class: `WriteStream`)*
- `clearLine` — instance *(class: `WriteStream`)*
- `clearScreenDown` — instance *(class: `WriteStream`)*
- `cursorTo` — instance *(class: `WriteStream`)*
- `getColorDepth` — instance *(class: `WriteStream`)*
- `getWindowSize` — instance *(class: `WriteStream`)*
- `hasColors` — instance *(class: `WriteStream`)*
- `isatty` — module
- `moveCursor` — instance *(class: `WriteStream`)*
- `off` — instance *(class: `WriteStream`)*
- `on` — instance *(class: `WriteStream`)*
- `once` — instance *(class: `WriteStream`)*
- `removeAllListeners` — instance *(class: `WriteStream`)*
- `removeListener` — instance *(class: `WriteStream`)*
- `setRawMode` — instance *(class: `ReadStream`)*

## `url`

### Classes

- `URL`
- `URLPattern`
- `URLSearchParams`
- `Url`

### Methods

- `Url` — module
- `domainToASCII` — module
- `domainToUnicode` — module
- `exec` — instance *(class: `URLPattern`)*
- `fileURLToPath` — module
- `fileURLToPathBuffer` — module
- `format` — module
- `parse` — module
- `pathToFileURL` — module
- `resolve` — module
- `resolveObject` — module
- `test` — instance *(class: `URLPattern`)*
- `urlToHttpOptions` — module

### Properties

- `default`

## `util`

### Classes

- `MIMEParams`
- `MIMEType`
- `TextDecoder`
- `TextEncoder`

### Methods

- `MIMEParams` — module
- `MIMEType` — module
- `_errnoException` — module
- `_exceptionWithHostPort` — module
- `_extend` — module
- `aborted` — module
- `callbackify` — module
- `convertProcessSignalToExitCode` — module
- `debug` — module
- `debuglog` — module
- `deprecate` — module
- `diff` — module
- `format` — module
- `formatWithOptions` — module
- `getCallSites` — module
- `getSystemErrorMap` — module
- `getSystemErrorMessage` — module
- `getSystemErrorName` — module
- `inherits` — module
- `inspect` — module
- `isArray` — module
- `isDeepStrictEqual` — module
- `parseArgs` — module
- `parseEnv` — module
- `promisify` — module
- `setTraceSigInt` — module
- `stripVTControlCharacters` — module
- `styleText` — module
- `toUSVString` — module
- `transferableAbortController` — module
- `transferableAbortSignal` — module

### Properties

- `default`
- `types`

## `util/types`

### Methods

- `isAnyArrayBuffer` — module
- `isArgumentsObject` — module
- `isArrayBuffer` — module
- `isArrayBufferView` — module
- `isAsyncFunction` — module
- `isBigInt64Array` — module
- `isBigIntObject` — module
- `isBigUint64Array` — module
- `isBooleanObject` — module
- `isBoxedPrimitive` — module
- `isCryptoKey` — module
- `isDataView` — module
- `isDate` — module
- `isExternal` — module
- `isFloat16Array` — module
- `isFloat32Array` — module
- `isFloat64Array` — module
- `isGeneratorFunction` — module
- `isGeneratorObject` — module
- `isInt16Array` — module
- `isInt32Array` — module
- `isInt8Array` — module
- `isKeyObject` — module
- `isMap` — module
- `isMapIterator` — module
- `isModuleNamespaceObject` — module
- `isNativeError` — module
- `isNumberObject` — module
- `isPromise` — module
- `isProxy` — module
- `isRegExp` — module
- `isSet` — module
- `isSetIterator` — module
- `isSharedArrayBuffer` — module
- `isStringObject` — module
- `isSymbolObject` — module
- `isTypedArray` — module
- `isUint16Array` — module
- `isUint32Array` — module
- `isUint8Array` — module
- `isUint8ClampedArray` — module
- `isWeakMap` — module
- `isWeakSet` — module

## `v8`

### Classes

- `DefaultDeserializer`
- `DefaultSerializer`
- `Deserializer`
- `GCProfiler`
- `Serializer`

### Methods

- `addDeserializeCallback` — instance *(class: `startupSnapshot`)*
- `addSerializeCallback` — instance *(class: `startupSnapshot`)*
- `cachedDataVersionTag` — module
- `createHook` — instance *(class: `promiseHooks`)*
- `deserialize` — module
- `getCppHeapStatistics` — module
- `getHeapCodeStatistics` — module ⚠ **stub** — all fields 0; Perry compiles AOT, there is no JIT code heap (#4916)
- `getHeapSnapshot` — module
- `getHeapSpaceStatistics` — module ⚠ **stub** — Node space names with all live usage attributed to old_space from Perry arenas; other spaces report 0 (#4916)
- `getHeapStatistics` — module ⚠ **stub** — Node shape, Perry numbers: total_heap_size/used_heap_size/malloced_memory/total_allocated_bytes from Perry arenas, total_physical_size=RSS, heap_size_limit fixed ~2GB (not enforced); *_executable, external_memory, global-handles and zap fields are 0 (#4916)
- `getWireFormatVersion` — instance *(class: `Deserializer`)*
- `isBuildingSnapshot` — instance *(class: `startupSnapshot`)*
- `isStringOneByteRepresentation` — module
- `onAfter` — instance *(class: `promiseHooks`)*
- `onBefore` — instance *(class: `promiseHooks`)*
- `onInit` — instance *(class: `promiseHooks`)*
- `onSettled` — instance *(class: `promiseHooks`)*
- `queryObjects` — module
- `readDouble` — instance *(class: `Deserializer`)*
- `readHeader` — instance *(class: `Deserializer`)*
- `readRawBytes` — instance *(class: `Deserializer`)*
- `readUint32` — instance *(class: `Deserializer`)*
- `readUint64` — instance *(class: `Deserializer`)*
- `readValue` — instance *(class: `Deserializer`)*
- `releaseBuffer` — instance *(class: `Serializer`)*
- `serialize` — module
- `setDeserializeMainFunction` — instance *(class: `startupSnapshot`)*
- `setFlagsFromString` — module
- `setHeapSnapshotNearHeapLimit` — module
- `start` — instance *(class: `GCProfiler`)*
- `startCpuProfile` — module
- `stop` — instance *(class: `GCProfiler`)* ⚠ **stub** — report has the Node shape but the statistics array is always empty (#4916)
- `stopCoverage` — module
- `takeCoverage` — module
- `transferArrayBuffer` — instance *(class: `Serializer`)*
- `transferArrayBuffer` — instance *(class: `Deserializer`)*
- `writeDouble` — instance *(class: `Serializer`)*
- `writeHeader` — instance *(class: `Serializer`)*
- `writeHeapSnapshot` — module
- `writeRawBytes` — instance *(class: `Serializer`)*
- `writeUint32` — instance *(class: `Serializer`)*
- `writeUint64` — instance *(class: `Serializer`)*
- `writeValue` — instance *(class: `Serializer`)*

### Properties

- `promiseHooks`
- `startupSnapshot`

## `vm`

### Classes

- `Script`

### Methods

- `compileFunction` — module
- `createCachedData` — instance
- `createContext` — module
- `createScript` — module
- `dependencySpecifiers` — instance
- `error` — instance
- `evaluate` — instance
- `hasAsyncGraph` — instance
- `hasTopLevelAwait` — instance
- `identifier` — instance
- `instantiate` — instance
- `isContext` — module
- `link` — instance
- `linkRequests` — instance
- `measureMemory` — module
- `moduleRequests` — instance
- `namespace` — instance
- `runInContext` — module
- `runInNewContext` — module
- `runInThisContext` — module
- `setExport` — instance
- `status` — instance

### Properties

- `constants`
- `default`

## `wasi`

### Classes

- `WASI`

### Methods

- `WASI` — module
- `finalizeBindings` — instance *(class: `WASI`)*
- `getImportObject` — instance *(class: `WASI`)*
- `initialize` — instance *(class: `WASI`)*
- `start` — instance *(class: `WASI`)*

### Properties

- `wasiImport`

## `worker_threads`

### Classes

- `BroadcastChannel`
- `MessageChannel`
- `MessagePort`
- `Worker`

### Methods

- `BroadcastChannel` — module
- `MessageChannel` — module
- `addEventListener` — instance
- `cpuUsage` — instance *(class: `Worker`)*
- `getEnvironmentData` — module
- `getHeapSnapshot` — instance *(class: `Worker`)*
- `getHeapStatistics` — instance *(class: `Worker`)*
- `isMarkedAsUntransferable` — module
- `markAsUncloneable` — module
- `markAsUntransferable` — module
- `moveMessagePortToContext` — module
- `off` — instance *(class: `Worker`)*
- `on` — instance *(class: `Worker`)*
- `once` — instance *(class: `Worker`)*
- `postMessageToThread` — module
- `receiveMessageOnPort` — module
- `ref` — instance *(class: `Worker`)*
- `reload` — instance *(class: `Worker`)*
- `removeEventListener` — instance
- `setEnvironmentData` — module
- `startCpuProfile` — instance *(class: `Worker`)*
- `startHeapProfile` — instance *(class: `Worker`)*
- `terminate` — instance *(class: `Worker`)*
- `unref` — instance *(class: `Worker`)*

### Properties

- `SHARE_ENV`
- `isInternalThread`
- `isMainThread`
- `locks`
- `parentPort`
- `resourceLimits`
- `threadId`
- `threadName`
- `workerData`

## `zlib`

### Classes

- `BrotliCompress`
- `BrotliCompress`
- `BrotliDecompress`
- `BrotliDecompress`
- `Deflate`
- `Deflate`
- `DeflateRaw`
- `DeflateRaw`
- `Gunzip`
- `Gunzip`
- `Gzip`
- `Gzip`
- `Inflate`
- `Inflate`
- `InflateRaw`
- `InflateRaw`
- `Unzip`
- `Unzip`
- `ZstdCompress`
- `ZstdDecompress`

### Methods

- `brotliCompress` — module
- `brotliCompressSync` — module
- `brotliDecompress` — module
- `brotliDecompressSync` — module
- `crc32` — module
- `createBrotliCompress` — module ⚠ **stub** — params/quality options accepted but ignored, warns once (#4917)
- `createBrotliDecompress` — module ⚠ **stub** — params/quality options accepted but ignored, warns once (#4917)
- `createDeflate` — module ⚠ **stub** — level honored; strategy/memLevel validated but not applied (#4917)
- `createDeflateRaw` — module ⚠ **stub** — level honored; strategy/memLevel validated but not applied (#4917)
- `createGunzip` — module
- `createGzip` — module ⚠ **stub** — level honored; strategy/memLevel validated but not applied (#4917)
- `createInflate` — module
- `createInflateRaw` — module
- `createUnzip` — module
- `createZstdCompress` — module ⚠ **stub** — params/quality options accepted but ignored, warns once (#4917)
- `createZstdDecompress` — module ⚠ **stub** — params/quality options accepted but ignored, warns once (#4917)
- `deflate` — module
- `deflateRaw` — module
- `deflateRawSync` — module
- `deflateSync` — module
- `gunzip` — module
- `gunzipSync` — module
- `gzip` — module
- `gzipSync` — module
- `inflate` — module
- `inflateRaw` — module
- `inflateRawSync` — module
- `inflateSync` — module
- `unzip` — module
- `unzipSync` — module
- `zstdCompress` — module
- `zstdCompressSync` — module
- `zstdDecompress` — module
- `zstdDecompressSync` — module

### Properties

- `codes`
- `constants`
