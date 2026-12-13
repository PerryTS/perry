
// Preview 1 filesystem over a synchronous subset of node:fs: node:fs itself for
// granted host directories, memoryFs() otherwise. `preopens` are {name, root}:
// the guest's path for a directory and the backend's path for it.

// Preview 1 rights: the two the host tells apart, and every defined one.
const READ = 2n, WRITE = 64n, ALL_RIGHTS = 0x3fffffffn;
// A failure of the host's own setup, reported by its message alone.
const setupError = message => Object.assign(new Error(message), { setup: true });

function createWasiFs(fs, preopens, memory, bytes) {
    const codes = {
        EACCES: 2, EBADF: 8, EBUSY: 10, EEXIST: 20, EFBIG: 22, EINVAL: 28, EIO: 29, EISDIR: 31,
        ELOOP: 32, EMFILE: 33, EMLINK: 34, ENAMETOOLONG: 37, ENFILE: 41, ENOENT: 44, ENOSPC: 51,
        ENOSYS: 52, ENOTDIR: 54, ENOTEMPTY: 55, ENOTSUP: 58, ENXIO: 60, EPERM: 63, EROFS: 69, EXDEV: 75,
        // node:fs refusing a path under the ancestors-only "/".
        ERR_INVALID_ARG_VALUE: 63,
    };
    const fail = code => { throw Object.assign(new Error(code), { code }); };
    const decoder = new TextDecoder(), encoder = new TextEncoder();
    const text = (p, n) => decoder.decode(bytes(p, n));
    const fds = new Map(preopens.map((pre, i) => [3 + i, { dir: true, preopen: true, pre, parts: [] }]));
    // Descriptors below 3 are the host's stdio, which has no file operations.
    const get = fd => fds.get(fd) || fail(fd < 3 ? "ENOSYS" : "EBADF");
    const file = fd => { const entry = get(fd); return entry.dir ? fail("EISDIR") : entry; };
    // memoryFs() does not know how a file was opened, so the mode is checked here.
    const opened = (fd, right) => { const entry = file(fd); return entry.rights & right ? entry : fail("EBADF"); };
    const split = path => path.split("/").filter(part => part && part !== ".");
    const join = (pre, parts) => parts.length ? pre.root.replace(/\/$/, "") + "/" + parts.join("/") : pre.root;

    // The granted directory holding an absolute path, and the rest of the path.
    function locate(path) {
        const wanted = split(path);
        let best;
        for (const pre of preopens) {
            if (pre.ancestorsOnly) continue;
            for (const base of [pre.name, pre.root]) {
                const prefix = split(base);
                if (prefix.every((part, i) => wanted[i] === part) && !(best?.length >= prefix.length)) {
                    best = { pre, length: prefix.length };
                }
            }
        }
        return best && { pre: best.pre, rest: wanted.slice(best.length) };
    }

    // The only way from a guest path to a backend path. Every component is
    // walked, including the ones an open directory already holds, and symlinks
    // are expanded here, so the result never passes through one or leaves a
    // granted directory. Another host process can still swap a component
    // between this walk and its use: node:fs has no openat.
    function resolve(entry, path, follow) {
        if (!entry.dir) fail("ENOTDIR");
        if (!path) fail("ENOENT");
        if (path[0] === "/" || path.includes("\0")) fail("EPERM");
        let { pre } = entry;
        const parts = [], queue = [...entry.parts, ...path.split("/")];
        for (let links = 0; queue.length;) {
            const part = queue.shift();
            if (part === "" || part === ".") continue;
            if (part === "..") {
                if (!parts.length) fail("EPERM");
                parts.pop();
                continue;
            }
            parts.push(part);
            if (!queue.length && !follow) break;
            let stat;
            try {
                stat = fs.lstatSync(join(pre, parts));
            } catch (error) {
                if (error.code === "ENOENT" && !split(queue.join("/")).length) break;
                throw error;
            }
            if (stat.isSymbolicLink()) {
                if (++links > 40) fail("ELOOP");
                let target = fs.readlinkSync(join(pre, parts));
                parts.pop();
                if (target[0] === "/") {
                    const inside = locate(target) || fail("EPERM");
                    pre = inside.pre;
                    parts.length = 0;
                    target = inside.rest.join("/");
                }
                queue.unshift(...target.split("/"));
            } else if (queue.length && !stat.isDirectory()) {
                fail("ENOTDIR");
            }
        }
        return { pre, parts, path: join(pre, parts) };
    }

    // The guest's spelling of a host path inside a granted directory.
    function guestPath(path) {
        const inside = locate(path);
        return inside && "/" + [...split(inside.pre.name), ...inside.rest].join("/");
    }

    const at = (fd, p, n, follow) => resolve(get(fd), text(p, n), follow);
    const child = location => location.parts.length ? location.path : fail("EBUSY");
    // A granted directory itself cannot be removed or renamed, under its own
    // grant or under one around it.
    const movable = location =>
        preopens.some(pre => pre.root === location.path) ? fail("EBUSY") : child(location);

    // A new link names something under a grant without "..", so it stays inside
    // wherever it or its directory is renamed. What already exists of the target
    // is walked, so it cannot pass through a link that leads out.
    function checkTarget(target, location) {
        if (split(target).includes("..")) fail("EPERM");
        let from = { dir: true, pre: location.pre, parts: location.parts.slice(0, -1) };
        if (target[0] === "/") {
            const inside = locate(target) || fail("EPERM");
            from = { dir: true, pre: inside.pre, parts: [] };
            target = inside.rest.join("/");
        }
        try {
            resolve(from, target, true);
        } catch (error) {
            // Nothing is reachable past these, so there is nothing left to follow.
            if (!["ENOENT", "ENOTDIR", "ELOOP"].includes(error.code)) throw error;
        }
    }

    const type = stat => stat.isDirectory() ? 3 : stat.isFile() ? 4 : stat.isSymbolicLink() ? 7 : 0;
    function filestat(p, stat) {
        bytes(p, 64).fill(0);
        const view = memory();
        view.setUint8(p + 16, type(stat));
        view.setBigUint64(p, stat.dev, true);
        view.setBigUint64(p + 8, stat.ino, true);
        [stat.nlink, stat.size, stat.atimeNs, stat.mtimeNs, stat.ctimeNs]
            .forEach((value, i) => view.setBigUint64(p + 24 + 8 * i, value, true));
    }
    const stat = path => fs.lstatSync(path, { bigint: true });
    const entryStat = entry => entry.dir
        ? stat(resolve(entry, ".", true).path)
        : fs.fstatSync(entry.handle, { bigint: true });

    // fstflags: 1 sets atime, 2 sets it to now, 4 and 8 the same for mtime.
    function times(old, atime, mtime, flags) {
        const pick = (value, was, bits) =>
            bits & 2 ? Date.now() / 1000 : Number(bits & 1 ? value : was) / 1e9;
        return [pick(atime, old.atimeNs, flags), pick(mtime, old.mtimeNs, flags >> 2)];
    }

    function transfer(iovs, count, done, each) {
        let total = 0;
        for (let i = 0; i < count; ++i) {
            const view = memory();
            const length = view.getUint32(iovs + 8 * i + 4, true);
            let moved;
            try {
                moved = each(bytes(view.getUint32(iovs + 8 * i, true), length), total);
            } catch (error) {
                // Bytes already moved are reported; the next call gets the error.
                if (!total) throw error;
                break;
            }
            total += moved;
            if (moved < length) break;
        }
        memory().setUint32(done, total, true);
    }
    const read = (entry, position) => (buffer, total) =>
        fs.readSync(entry.handle, buffer, 0, buffer.length, position + total);
    const write = (entry, position) => (buffer, total) =>
        fs.writeSync(entry.handle, buffer, 0, buffer.length, position + total);

    const endOf = entry => Number(fs.fstatSync(entry.handle, { bigint: true }).size);

    function open(entry) {
        let fd = 3;
        while (fds.has(fd)) ++fd;
        fds.set(fd, entry);
        return fd;
    }

    const calls = {
        fd_prestat_get(fd, p) {
            const entry = fds.get(fd);
            if (!entry?.preopen) fail("EBADF");
            memory().setUint32(p, 0, true);
            memory().setUint32(p + 4, encoder.encode(entry.pre.name).length, true);
        },
        fd_prestat_dir_name(fd, p, n) {
            const entry = fds.get(fd);
            if (!entry?.preopen) fail("EBADF");
            bytes(p, n).set(encoder.encode(entry.pre.name).subarray(0, n));
        },
        fd_close(fd) {
            const entry = get(fd);
            if (!entry.dir) fs.closeSync(entry.handle);
            fds.delete(fd);
        },
        fd_renumber(from, to) {
            const entry = get(from);
            if (from === to) return;
            const old = get(to);
            if (!old.dir) fs.closeSync(old.handle);
            fds.set(to, entry);
            fds.delete(from);
        },
        fd_fdstat_get(fd, p) {
            const entry = get(fd);
            const kind = type(entryStat(entry));
            bytes(p, 24).fill(0);
            const view = memory();
            view.setUint8(p, kind);
            view.setUint16(p + 2, entry.append ? 1 : 0, true);
            view.setBigUint64(p + 8, entry.dir ? ALL_RIGHTS : entry.rights, true);
            view.setBigUint64(p + 16, entry.dir ? ALL_RIGHTS : 0n, true);
        },
        fd_fdstat_set_flags(fd, flags) { file(fd).append = (flags & 1) !== 0; },
        fd_filestat_get(fd, p) { filestat(p, entryStat(get(fd))); },
        fd_filestat_set_size(fd, size) {
            const entry = file(fd);
            if (!(entry.rights & WRITE)) fail("EINVAL");
            fs.ftruncateSync(entry.handle, Number(size));
        },
        fd_filestat_set_times(fd, atime, mtime, flags) {
            const entry = get(fd);
            const values = times(entryStat(entry), atime, mtime, flags);
            if (entry.dir) fs.lutimesSync(resolve(entry, ".", true).path, ...values);
            else fs.futimesSync(entry.handle, ...values);
        },
        fd_advise: fd => void file(fd),
        fd_allocate(fd, offset, length) {
            const { handle } = opened(fd, WRITE);
            const end = offset + length;
            if (fs.fstatSync(handle, { bigint: true }).size < end) fs.ftruncateSync(handle, Number(end));
        },
        fd_sync(fd) { const entry = get(fd); if (!entry.dir) fs.fsyncSync(entry.handle); },
        fd_datasync(fd) { const entry = get(fd); if (!entry.dir) fs.fdatasyncSync(entry.handle); },
        fd_read(fd, iovs, count, done) {
            const entry = opened(fd, READ);
            transfer(iovs, count, done, read(entry, entry.position));
            entry.position += memory().getUint32(done, true);
        },
        fd_write(fd, iovs, count, done) {
            const entry = opened(fd, WRITE);
            if (entry.append) entry.position = endOf(entry);
            transfer(iovs, count, done, write(entry, entry.position));
            entry.position += memory().getUint32(done, true);
        },
        fd_pread(fd, iovs, count, offset, done) { transfer(iovs, count, done, read(opened(fd, READ), Number(offset))); },
        fd_pwrite(fd, iovs, count, offset, done) {
            const entry = opened(fd, WRITE);
            transfer(iovs, count, done, write(entry, entry.append ? endOf(entry) : Number(offset)));
        },
        fd_seek(fd, offset, whence, p) {
            const entry = file(fd);
            const base = whence === 0 ? 0 : whence === 1 ? entry.position : endOf(entry);
            const position = base + Number(offset);
            if (position < 0 || !Number.isSafeInteger(position) || whence > 2) fail("EINVAL");
            entry.position = position;
            memory().setBigUint64(p, BigInt(position), true);
        },
        fd_tell(fd, p) { memory().setBigUint64(p, BigInt(file(fd).position), true); },
        fd_readdir(fd, p, length, cookie, used) {
            const entry = get(fd);
            // A cookie is a position in the listing taken at cookie 0, as
            // readdir pages it: an entry present throughout is returned exactly
            // once however the directory changes, and a rewind sees changes.
            if (!cookie || !entry.listing) {
                entry.listing = fs.readdirSync(resolve(entry, ".", true).path, { withFileTypes: true });
            }
            let n = 0;
            for (let i = Number(cookie); i < entry.listing.length && n < length; ++i) {
                const name = encoder.encode(entry.listing[i].name);
                const record = new Uint8Array(24 + name.length);
                const view = new DataView(record.buffer);
                view.setBigUint64(0, BigInt(i + 1), true);
                view.setUint32(16, name.length, true);
                view.setUint8(20, type(entry.listing[i]));
                record.set(name, 24);
                const take = Math.min(record.length, length - n);
                bytes(p + n, take).set(record.subarray(0, take));
                n += take;
            }
            memory().setUint32(used, n, true);
        },
        path_open(fd, lookup, p, n, oflags, rights, inheriting, fdflags, opened) {
            const create = oflags & 1, directory = oflags & 2, exclusive = create && oflags & 4, truncate = oflags & 8;
            const reads = (rights & READ) !== 0n, writes = (rights & WRITE) !== 0n;
            const location = at(fd, p, n, lookup & 1 && !exclusive);
            let found;
            try {
                found = fs.lstatSync(location.path);
            } catch (error) {
                if (error.code !== "ENOENT" || !create) throw error;
            }
            if (found && exclusive) fail("EEXIST");
            if (found?.isSymbolicLink()) fail("ELOOP");
            if (found?.isDirectory()) {
                if (writes || truncate) fail("EISDIR");
                memory().setUint32(opened, open({ dir: true, pre: location.pre, parts: location.parts }), true);
                return;
            }
            if (directory) fail(found ? "ENOTDIR" : "EINVAL");
            const c = fs.constants;
            const flags = (writes ? reads ? c.O_RDWR : c.O_WRONLY : c.O_RDONLY) | (c.O_NOFOLLOW || 0)
                | (create ? c.O_CREAT : 0) | (exclusive ? c.O_EXCL : 0) | (truncate ? c.O_TRUNC : 0);
            const handle = fs.openSync(location.path, flags, 0o666);
            memory().setUint32(opened,
                open({ handle, position: 0, append: (fdflags & 1) !== 0, rights }), true);
        },
        path_filestat_get(fd, lookup, p, n, out) { filestat(out, stat(at(fd, p, n, lookup & 1).path)); },
        path_filestat_set_times(fd, lookup, p, n, atime, mtime, flags) {
            const { path } = at(fd, p, n, lookup & 1);
            fs.lutimesSync(path, ...times(stat(path), atime, mtime, flags));
        },
        path_create_directory(fd, p, n) { fs.mkdirSync(child(at(fd, p, n, false))); },
        path_remove_directory(fd, p, n) {
            // A trailing slash would follow a final symlink and remove its
            // target. A leading one stays, so "/" is refused as absolute.
            const path = text(p, n).replace(/(?<=.)(\/\.?)+$/, "");
            fs.rmdirSync(movable(resolve(get(fd), path, false)));
        },
        path_unlink_file(fd, p, n) { fs.unlinkSync(child(at(fd, p, n, false))); },
        path_rename(fd, p, n, newFd, q, m) {
            fs.renameSync(movable(at(fd, p, n, false)), movable(at(newFd, q, m, false)));
        },
        path_link(fd, lookup, p, n, newFd, q, m) {
            const source = at(fd, p, n, lookup & 1).path;
            // link(2) follows a final symlink on some hosts, possibly outside.
            if (fs.lstatSync(source).isSymbolicLink()) fail("EPERM");
            fs.linkSync(source, child(at(newFd, q, m, false)));
        },
        path_symlink(p, n, fd, q, m) {
            const target = text(p, n);
            const location = at(fd, q, m, false);
            checkTarget(target, location);
            fs.symlinkSync(target, child(location));
        },
        path_readlink(fd, p, n, out, length, used) {
            const target = encoder.encode(fs.readlinkSync(at(fd, p, n, false).path)).subarray(0, length);
            bytes(out, target.length).set(target);
            memory().setUint32(used, target.length, true);
        },
    };
    const imports = {};
    for (const [name, call] of Object.entries(calls)) {
        imports[name] = (...args) => {
            try {
                call(...args);
                return 0;
            } catch (error) {
                if (typeof error.code !== "string") throw error;
                return codes[error.code] ?? codes.EIO;
            }
        };
    }
    return { imports, guestPath };
}

// wasi-libc's realpath() reads every ancestor of a path, including those above
// a granted directory. This adds a "/" that answers for them and nothing else.
// Its root is not a valid host path, so no other operation can reach the host.
function withAncestors(fs, preopens) {
    if (preopens.some(pre => pre.name === "/")) return { fs, preopens };
    const above = new Set();
    for (const pre of preopens) {
        const parts = pre.name.split("/").filter(Boolean);
        parts.forEach((part, i) => above.add(i ? "\0/" + parts.slice(0, i).join("/") : "\0"));
    }
    const no = () => false;
    const directory = {
        isDirectory: () => true, isFile: no, isSymbolicLink: no,
        dev: 0n, ino: 0n, nlink: 1n, size: 0n, atimeNs: 0n, mtimeNs: 0n, ctimeNs: 0n,
    };
    const answer = (path, found) => {
        if (above.has(path)) return found();
        throw Object.assign(new Error("ENOENT"), { code: "ENOENT" });
    };
    return {
        preopens: [...preopens, { name: "/", root: "\0", ancestorsOnly: true }],
        fs: {
            ...fs,
            lstatSync: (path, options) => path[0] === "\0"
                ? answer(path, () => directory) : fs.lstatSync(path, options),
            readlinkSync: path => path[0] === "\0"
                ? answer(path, () => { throw Object.assign(new Error("EINVAL"), { code: "EINVAL" }); })
                : fs.readlinkSync(path),
        },
    };
}

// The node:fs subset above over a tree in memory. It never follows symlinks:
// the caller hands it resolved paths.
function memoryFs() {
    const fail = code => { throw Object.assign(new Error(code), { code }); };
    const now = () => BigInt(Date.now()) * 1000000n;
    let inodes = 0n, handles = 0;
    const node = (kind, fields) => {
        const time = now();
        return { kind, ino: ++inodes, nlink: 1, size: 0, atimeNs: time, mtimeNs: time, ctimeNs: time, ...fields };
    };
    const directory = () => node(3, { entries: new Map() });
    const root = directory();
    const open = new Map();
    const names = path => path.split("/").filter(Boolean);
    function parent(path) {
        const parts = names(path), name = parts.pop();
        let dir = root;
        for (const part of parts) {
            dir = dir.entries.get(part) || fail("ENOENT");
            if (!dir.entries) fail("ENOTDIR");
        }
        return { dir, name };
    }
    function find(path) {
        if (!names(path).length) return root;
        const { dir, name } = parent(path);
        return dir.entries.get(name);
    }
    const need = path => find(path) || fail("ENOENT");
    function add(path, value) {
        const { dir, name } = parent(path);
        if (dir.entries.has(name)) fail("EEXIST");
        dir.entries.set(name, value);
        dir.mtimeNs = dir.ctimeNs = now();
    }
    function remove(path) {
        const { dir, name } = parent(path);
        --dir.entries.get(name).nlink;
        dir.entries.delete(name);
        dir.mtimeNs = dir.ctimeNs = now();
    }
    const kinds = value => ({
        isDirectory: () => value.kind === 3,
        isFile: () => value.kind === 4,
        isSymbolicLink: () => value.kind === 7,
    });
    const stats = value => ({
        ...kinds(value), dev: 1n, ino: value.ino, nlink: BigInt(value.nlink), size: BigInt(value.size),
        atimeNs: value.atimeNs, mtimeNs: value.mtimeNs, ctimeNs: value.ctimeNs,
    });
    function resize(value, size) {
        if (size > value.data.length) {
            const data = new Uint8Array(Math.max(size, 2 * value.data.length));
            data.set(value.data);
            value.data = data;
        } else if (size < value.size) {
            value.data.fill(0, size, value.size);
        }
        value.size = size;
        value.mtimeNs = value.ctimeNs = now();
    }
    function setTimes(value, atime, mtime) {
        value.atimeNs = BigInt(Math.round(atime * 1e9));
        value.mtimeNs = BigInt(Math.round(mtime * 1e9));
        value.ctimeNs = now();
    }

    const fs = {
        constants: { O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128, O_TRUNC: 512 },
        lstatSync: path => stats(need(path)),
        fstatSync: handle => stats(open.get(handle)),
        readlinkSync(path) {
            const value = need(path);
            return value.kind === 7 ? value.target : fail("EINVAL");
        },
        readdirSync(path) {
            const value = need(path);
            if (!value.entries) fail("ENOTDIR");
            return [...value.entries.keys()].sort()
                .map(name => ({ name, ...kinds(value.entries.get(name)) }));
        },
        mkdirSync: path => add(path, directory()),
        rmdirSync(path) {
            const value = need(path);
            if (!value.entries) fail("ENOTDIR");
            if (value.entries.size) fail("ENOTEMPTY");
            remove(path);
        },
        unlinkSync(path) {
            if (need(path).entries) fail("EISDIR");
            remove(path);
        },
        renameSync(from, to) {
            const source = need(from), target = find(to);
            if (source === target) return;
            if (to.startsWith(from + "/")) fail("EINVAL");
            if (target) {
                if (target.entries && !source.entries) fail("EISDIR");
                if (source.entries && !target.entries) fail("ENOTDIR");
                if (target.entries?.size) fail("ENOTEMPTY");
                remove(to);
            }
            add(to, source);
            const { dir, name } = parent(from);
            dir.entries.delete(name);
        },
        linkSync(from, to) {
            const value = need(from);
            if (value.entries) fail("EPERM");
            add(to, value);
            ++value.nlink;
        },
        symlinkSync: (target, path) => add(path, node(7, { target, size: new TextEncoder().encode(target).length })),
        openSync(path, flags) {
            let value = find(path);
            if (!value) {
                if (!(flags & 64)) fail("ENOENT");
                add(path, value = node(4, { data: new Uint8Array(0) }));
            }
            if (flags & 512) resize(value, 0);
            open.set(++handles, value);
            return handles;
        },
        closeSync: handle => void open.delete(handle),
        readSync(handle, buffer, offset, length, position) {
            const value = open.get(handle);
            const count = Math.max(0, Math.min(length, value.size - position));
            buffer.set(value.data.subarray(position, position + count), offset);
            return count;
        },
        writeSync(handle, buffer, offset, length, position) {
            const value = open.get(handle);
            if (!length) return 0;
            resize(value, Math.max(value.size, position + length));
            value.data.set(buffer.subarray(offset, offset + length), position);
            return length;
        },
        ftruncateSync: (handle, size) => resize(open.get(handle), size),
        futimesSync: (handle, atime, mtime) => setTimes(open.get(handle), atime, mtime),
        lutimesSync: (path, atime, mtime) => setTimes(need(path), atime, mtime),
        fsyncSync() {},
        fdatasyncSync() {},
    };
    fs.mkdirSync("/tmp");
    return fs;
}

// Node reaches host directories only when PERRY_WEB_PREOPEN lists them,
// ':'-separated. Without it, and in a browser, files live in memory.
async function hostFs(browser) {
    const granted = !browser && process.env.PERRY_WEB_PREOPEN?.split(":").filter(Boolean);
    if (!granted?.length) return { fs: memoryFs(), preopens: [{ name: "/", root: "/" }] };
    if (process.platform === "win32") throw new Error("PERRY_WEB_PREOPEN is not supported on Windows.");
    const fs = await import("node:fs");
    const { resolve } = await import("node:path");
    const preopens = granted.map(dir => {
        try {
            const root = fs.realpathSync(dir);
            if (!fs.statSync(root).isDirectory()) throw new Error("not a directory");
            return { name: resolve(dir), root };
        } catch (error) {
            throw setupError(`PERRY_WEB_PREOPEN entry "${dir}" cannot be used: ${error.message}`);
        }
    });
    return { ...withAncestors(fs, preopens), host: true };
}
