// Drives the Preview 1 imports of wasi-fs.js the way a guest does.
import assert from "node:assert/strict";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const source = fs.readFileSync(new URL("./wasi-fs.js", import.meta.url), "utf8");
const { createWasiFs, memoryFs, withAncestors, hostFs } =
    new Function(source + "\nreturn { createWasiFs, memoryFs, withAncestors, hostFs };")();

const OK = 0, EBADF = 8, EINVAL = 28, EEXIST = 20, ELOOP = 32, ENOENT = 44, ENOTDIR = 54, ENOTEMPTY = 55, EPERM = 63, EBUSY = 10;
const FOLLOW = 1, CREAT = 1, EXCL = 4, TRUNC = 8, APPEND = 1, READ = 2n, WRITE = 64n;

function guest(backend, preopens) {
    const buffer = new ArrayBuffer(1 << 16);
    const bytes = (p, n) => new Uint8Array(buffer, p, n);
    const { imports } = createWasiFs(backend, preopens, () => new DataView(buffer), bytes);
    const view = new DataView(buffer);
    const put = (p, value) => {
        const data = new TextEncoder().encode(value);
        bytes(p, data.length).set(data);
        return [p, data.length];
    };
    const api = {
        imports,
        open(path, { fd = 3, follow = FOLLOW, oflags = 0, rights = READ, fdflags = 0 } = {}) {
            const code = imports.path_open(fd, follow, ...put(0, path), oflags, rights, 0n, fdflags, 512);
            return { code, fd: code ? -1 : view.getUint32(512, true) };
        },
        stat: (path, follow = FOLLOW, fd = 3) => imports.path_filestat_get(fd, follow, ...put(0, path), 512),
        mkdir: path => imports.path_create_directory(3, ...put(0, path)),
        rmdir: path => imports.path_remove_directory(3, ...put(0, path)),
        unlink: path => imports.path_unlink_file(3, ...put(0, path)),
        rename: (from, to) => imports.path_rename(3, ...put(0, from), 3, ...put(1024, to)),
        link: (from, to, follow = 0) => imports.path_link(3, follow, ...put(0, from), 3, ...put(1024, to)),
        symlink: (target, path) => imports.path_symlink(...put(0, target), 3, ...put(1024, path)),
        readlink(path) {
            const code = imports.path_readlink(3, ...put(0, path), 2048, 256, 512);
            return code || new TextDecoder().decode(bytes(2048, view.getUint32(512, true)));
        },
        write(fd, ...values) {
            values.forEach((value, i) => {
                const [p, n] = put(4096 + 256 * i, value);
                view.setUint32(700 + 8 * i, p, true);
                view.setUint32(704 + 8 * i, n, true);
            });
            return imports.fd_write(fd, 700, values.length, 608);
        },
        read(fd) {
            view.setUint32(600, 8192, true);
            view.setUint32(604, 1024, true);
            assert.equal(imports.fd_read(fd, 600, 1, 608), OK);
            return new TextDecoder().decode(bytes(8192, view.getUint32(608, true)));
        },
        // The whole records of one fd_readdir call, and the cookie after them.
        page(fd, cookie, length) {
            assert.equal(imports.fd_readdir(fd, 16384, length, cookie, 512), OK);
            const names = [], end = 16384 + view.getUint32(512, true);
            for (let p = 16384; p + 24 <= end && p + 24 + view.getUint32(p + 16, true) <= end;) {
                const n = view.getUint32(p + 16, true);
                names.push(new TextDecoder().decode(bytes(p + 24, n)));
                cookie = view.getBigUint64(p, true);
                p += 24 + n;
            }
            return { names, cookie };
        },
        list: fd => api.page(fd, 0n, 4096).names,
    };
    return api;
}

// A granted directory next to a secret it must not reach. The guest knows the
// grant through an alias, as it does for /tmp on macOS.
function sandbox(t) {
    const base = fs.realpathSync(fs.mkdtempSync(join(tmpdir(), "perry-wasi-fs-")));
    t.after(() => fs.rmSync(base, { recursive: true, force: true }));
    const root = join(base, "root"), outside = join(base, "outside"), name = join(base, "alias");
    fs.mkdirSync(root);
    fs.mkdirSync(outside);
    fs.symlinkSync(root, name);
    fs.writeFileSync(join(outside, "secret"), "secret");
    fs.mkdirSync(join(root, "dir"));
    fs.writeFileSync(join(root, "dir", "file"), "inside");
    const untouched = () => {
        assert.deepEqual(fs.readdirSync(outside), ["secret"]);
        assert.equal(fs.readFileSync(join(outside, "secret"), "utf8"), "secret");
        assert.equal(fs.statSync(join(outside, "secret")).nlink, 1);
    };
    return { base, root, outside, name, untouched, wasi: guest(fs, [{ name, root }]) };
}

const posix = { skip: process.platform === "win32" };

test("dot-dot and absolute paths stay inside", posix, t => {
    const { wasi, outside, untouched } = sandbox(t);
    for (const path of ["..", "../outside/secret", "dir/../../outside/secret", join(outside, "secret")]) {
        assert.equal(wasi.open(path).code, EPERM, path);
        assert.equal(wasi.stat(path), EPERM, path);
    }
    assert.equal(wasi.open("../created", { oflags: CREAT, rights: WRITE }).code, EPERM);
    assert.equal(wasi.mkdir("../created"), EPERM);
    assert.equal(wasi.unlink("../outside/secret"), EPERM);
    assert.equal(wasi.rename("dir/file", "../outside/file"), EPERM);
    assert.equal(wasi.link("../outside/secret", "stolen"), EPERM);
    assert.equal(wasi.rmdir("."), EBUSY);
    assert.equal(wasi.stat("dir/../dir/file"), OK);
    untouched();
});

test("symlinks already on the host cannot lead out", posix, t => {
    const { wasi, root, outside, untouched } = sandbox(t);
    fs.symlinkSync("../outside/secret", join(root, "relative"));
    fs.symlinkSync(join(outside, "secret"), join(root, "absolute"));
    fs.symlinkSync(outside, join(root, "out"));
    fs.symlinkSync("../outside/new", join(root, "dangling"));
    for (const path of ["relative", "absolute", "out", "out/secret", "dir/../out/secret"]) {
        assert.equal(wasi.open(path).code, EPERM, path);
        assert.equal(wasi.stat(path), EPERM, path);
    }
    assert.equal(wasi.open("dangling", { oflags: CREAT, rights: WRITE }).code, EPERM);
    assert.equal(wasi.open("relative", { follow: 0 }).code, ELOOP);
    assert.equal(wasi.open("dangling", { oflags: CREAT | EXCL, rights: WRITE }).code, EEXIST);
    assert.equal(wasi.open("out/new", { follow: 0, oflags: CREAT, rights: WRITE }).code, EPERM);
    assert.equal(wasi.mkdir("out/new"), EPERM);
    assert.equal(wasi.unlink("out/secret"), EPERM);
    assert.equal(wasi.rename("dir/file", "out/file"), EPERM);
    assert.equal(wasi.rename("out/secret", "stolen"), EPERM);
    // macOS link(2) follows a symlink.
    assert.equal(wasi.link("absolute", "stolen"), EPERM);
    assert.equal(wasi.link("absolute", "stolen", FOLLOW), EPERM);
    assert.equal(wasi.rmdir("out"), ENOTDIR);
    // The link itself is the guest's to inspect and remove.
    assert.equal(wasi.stat("relative", 0), OK);
    assert.equal(wasi.readlink("relative"), "../outside/secret");
    assert.equal(wasi.unlink("out"), OK);
    untouched();
});

test("the guest cannot create a link that points outside", posix, t => {
    const { wasi, outside, name, root, untouched } = sandbox(t);
    assert.equal(wasi.symlink(join(outside, "secret"), "a"), EPERM);
    assert.equal(wasi.symlink("../outside/secret", "a"), EPERM);
    assert.equal(wasi.symlink("../../outside/secret", "dir/a"), EPERM);
    assert.equal(wasi.symlink(name + "/../outside/secret", "a"), EPERM);
    assert.deepEqual(fs.readdirSync(root), ["dir"]);
    // Both spellings of the grant are inside it.
    assert.equal(wasi.symlink(name + "/dir/file", "by-name"), OK);
    assert.equal(wasi.symlink(root + "/dir/file", "by-root"), OK);
    assert.equal(wasi.symlink("file", "dir/down"), OK);
    for (const path of ["by-name", "by-root", "dir/down"]) assert.equal(wasi.read(wasi.open(path).fd), "inside");
    assert.equal(wasi.symlink("loop", "loop"), OK);
    assert.equal(wasi.stat("loop"), ELOOP);
    untouched();
});

test("a link cannot climb out through another link", posix, t => {
    const { wasi, root, untouched } = sandbox(t);
    assert.equal(wasi.symlink(".", "x"), OK);
    assert.equal(wasi.symlink("x/../outside/secret", "evil"), EPERM);
    assert.deepEqual(fs.readdirSync(root).sort(), ["dir", "x"]);
    untouched();
});

test("a target cannot pass through a host link that leads out", posix, t => {
    const { wasi, root, outside, name, untouched } = sandbox(t);
    fs.symlinkSync(outside, join(root, "out"));
    for (const target of ["out", "out/secret", name + "/out/secret", "dir/../out"]) {
        assert.equal(wasi.symlink(target, "a"), EPERM, target);
    }
    assert.deepEqual(fs.readdirSync(root).sort(), ["dir", "out"]);
    untouched();
});

// Relative targets without ".." point inside wherever the link is moved.
test("renaming a link to the root cannot make it escape", posix, t => {
    const { wasi, root } = sandbox(t);
    assert.equal(wasi.symlink("../x", "dir/up"), EPERM);
    assert.equal(wasi.symlink("file", "dir/down"), OK);
    assert.equal(wasi.rename("dir/down", "down"), OK);
    assert.equal(fs.readlinkSync(join(root, "down")), "file");
});

test("renaming a directory upward cannot make its links escape", posix, t => {
    const { wasi, root } = sandbox(t);
    assert.equal(wasi.mkdir("dir/sub"), OK);
    assert.equal(wasi.symlink("../../x", "dir/sub/up"), EPERM);
    assert.equal(wasi.symlink("new/file", "dir/sub/down"), OK);
    assert.equal(wasi.rename("dir/sub", "sub"), OK);
    assert.deepEqual(fs.readdirSync(join(root, "sub")), ["down"]);
});

test("an open directory is checked again on every use", posix, t => {
    const { wasi, root, outside, untouched } = sandbox(t);
    const { fd } = wasi.open("dir");
    assert.equal(wasi.stat("file", FOLLOW, fd), OK);
    assert.equal(wasi.stat("../../outside/secret", FOLLOW, fd), EPERM);
    fs.symlinkSync(outside, join(root, "evil"));
    assert.equal(wasi.rename("dir", "moved"), OK);
    assert.equal(wasi.rename("evil", "dir"), OK);
    assert.equal(wasi.open("secret", { fd }).code, EPERM);
    untouched();
});

test("host paths are spelled as the guest sees them", posix, () => {
    const preopens = [{ name: "/tmp", root: "/private/tmp" }];
    const { guestPath } = createWasiFs(memoryFs(), preopens);
    assert.equal(guestPath("/private/tmp/a"), "/tmp/a");
    assert.equal(guestPath("/tmp"), "/tmp");
    assert.equal(guestPath("/private/var"), undefined);
});

test("ancestors of a grant are visible as directories and nothing more", posix, t => {
    const { base, root, outside, untouched } = sandbox(t);
    const granted = withAncestors(fs, [{ name: root, root }]);
    const wasi = guest(granted.fs, granted.preopens);
    // The second preopen is the added "/".
    const at = path => path.slice(1);
    for (const path of [".", at(base)]) assert.equal(wasi.stat(path, FOLLOW, 4), OK, path);
    for (const path of [at(outside), at(join(outside, "secret")), "etc", at(base) + "/missing"]) {
        assert.equal(wasi.stat(path, FOLLOW, 4), ENOENT, path);
        assert.equal(wasi.open(path, { fd: 4 }).code, ENOENT, path);
    }
    const listing = wasi.open(at(base), { fd: 4 });
    assert.equal(wasi.imports.fd_readdir(listing.fd, 16384, 4096, 0n, 512), EPERM);
    assert.equal(wasi.open(at(outside) + "/new", { fd: 4, oflags: CREAT, rights: WRITE }).code, ENOENT);
    // It is not a grant: a link may still not point there.
    assert.equal(wasi.symlink(join(outside, "secret"), "a"), EPERM);
    untouched();
});

// wasi-libc asks for an absolute path to a grant as ".", and "/" is never one.
test("no spelling removes or renames a granted directory", posix, t => {
    const { root, name } = sandbox(t);
    const nested = join(root, "dir");
    const wasi = guest(fs, [{ name, root }, { name: nested, root: nested }]);
    fs.unlinkSync(join(nested, "file"));
    for (const path of ["/", "//", "/."]) assert.equal(wasi.rmdir(path), EPERM, path);
    for (const path of [".", "./", "./."]) assert.equal(wasi.rmdir(path), EBUSY, path);
    // Nor through the grant around it.
    assert.equal(wasi.rmdir("dir"), EBUSY);
    assert.equal(wasi.rename("dir", "moved"), EBUSY);
    assert.equal(wasi.mkdir("dir"), EEXIST);
    assert.deepEqual(fs.readdirSync(root), ["dir"]);
});

test("a granted entry that is not a directory is named", posix, async t => {
    const { base, root, outside } = sandbox(t);
    const saved = process.env.PERRY_WEB_PREOPEN;
    t.after(() => saved === undefined
        ? delete process.env.PERRY_WEB_PREOPEN : process.env.PERRY_WEB_PREOPEN = saved);
    for (const entry of [join(base, "missing"), join(outside, "secret")]) {
        process.env.PERRY_WEB_PREOPEN = root + ":" + entry;
        await assert.rejects(hostFs(false), error =>
            error.setup && error.message.startsWith(`PERRY_WEB_PREOPEN entry "${entry}" cannot be used: `));
    }
});

test("a failed later buffer reports what was already written", () => {
    const memory = memoryFs();
    const { writeSync } = memory;
    let calls = 0;
    memory.writeSync = (...args) => {
        if (++calls === 2) throw Object.assign(new Error("ENOSPC"), { code: "ENOSPC" });
        return writeSync(...args);
    };
    const wasi = guest(memory, [{ name: "/", root: "/" }]);
    const { fd } = wasi.open("a", { oflags: CREAT, rights: READ | WRITE });
    assert.equal(wasi.write(fd, "one", "two"), OK);
    assert.equal(wasi.write(fd, "!"), OK);
    wasi.imports.fd_seek(fd, 0n, 0, 512);
    assert.equal(wasi.read(fd), "one!");
});

const backends = {
    memory: () => guest(memoryFs(), [{ name: "/", root: "/" }]),
    node: t => sandbox(t).wasi,
};

for (const [label, make] of Object.entries(backends)) {
    const options = label === "memory" ? {} : posix;

    test(`edge writes and removals on the ${label} backend`, options, t => {
        const wasi = make(t);
        const { fd } = wasi.open("a", { oflags: CREAT, rights: READ | WRITE });
        wasi.write(fd, "abc");
        wasi.imports.fd_seek(fd, 99n, 0, 512);
        assert.equal(wasi.write(fd, ""), OK);
        assert.equal(wasi.imports.fd_seek(fd, 0x20000000000001n, 0, 512), EINVAL);
        wasi.imports.fd_fdstat_set_flags(fd, APPEND);
        wasi.write(fd, "d");
        assert.equal(wasi.imports.fd_pwrite(fd, 700, 1, 0n, 608), OK);
        wasi.imports.fd_seek(fd, 0n, 0, 512);
        assert.equal(wasi.read(fd), "abcdd");
        assert.equal(wasi.mkdir("real"), OK);
        assert.equal(wasi.symlink("real", "l"), OK);
        assert.equal(wasi.rmdir("l/"), ENOTDIR);
        assert.equal(wasi.rmdir("real/"), OK);
    });

    // Pages walk the listing taken at cookie 0: an entry that stays is listed
    // once however the directory changes in between, and a rewind sees changes.
    test(`paged directory reads on the ${label} backend`, options, t => {
        const wasi = make(t);
        assert.equal(wasi.mkdir("d"), OK);
        for (const name of ["a", "b", "c"]) wasi.open("d/" + name, { oflags: CREAT, rights: WRITE });
        const { fd } = wasi.open("d");
        // One record and part of the next.
        const first = wasi.page(fd, 0n, 40);
        assert.equal(first.names.length, 1);
        assert.equal(wasi.unlink("d/" + first.names[0]), OK);
        wasi.open("d/0", { oflags: CREAT, rights: WRITE });
        const rest = wasi.page(fd, first.cookie, 4096);
        assert.deepEqual([...first.names, ...rest.names].sort(), ["a", "b", "c"]);
        assert.deepEqual(wasi.page(fd, rest.cookie, 4096).names, []);
        assert.equal(wasi.list(fd).length, 3);
        assert.ok(wasi.list(fd).includes("0"));
    });

    test(`files round-trip on the ${label} backend`, options, t => {
        const wasi = make(t);
        assert.equal(wasi.mkdir("work"), OK);
        assert.equal(wasi.mkdir("work"), EEXIST);
        const out = wasi.open("work/a", { oflags: CREAT | TRUNC, rights: READ | WRITE });
        assert.equal(wasi.write(out.fd, "hello "), OK);
        assert.equal(wasi.write(out.fd, "world"), OK);
        assert.equal(wasi.imports.fd_seek(out.fd, 6n, 0, 512), OK);
        assert.equal(wasi.read(out.fd), "world");
        assert.equal(wasi.imports.fd_close(out.fd), OK);
        const more = wasi.open("work/a", { rights: WRITE, fdflags: APPEND });
        assert.equal(wasi.write(more.fd, "!"), OK);
        wasi.imports.fd_close(more.fd);
        const only = wasi.open("work/a");
        assert.equal(wasi.write(only.fd, "x"), EBADF);
        assert.equal(wasi.imports.fd_filestat_set_size(only.fd, 0n), EINVAL);
        assert.equal(wasi.read(only.fd), "hello world!");
        assert.equal(wasi.open("work/a", { oflags: CREAT | EXCL, rights: WRITE }).code, EEXIST);
        assert.equal(wasi.open("work/missing").code, ENOENT);
        assert.equal(wasi.stat("work/a/b"), ENOTDIR);
        assert.equal(wasi.stat("work/a/"), ENOTDIR);
        assert.equal(wasi.rmdir("work"), ENOTEMPTY);
        assert.equal(wasi.link("work/a", "work/b"), OK);
        assert.equal(wasi.symlink("a", "work/c"), OK);
        assert.equal(wasi.readlink("work/c"), "a");
        assert.equal(wasi.rename("work/b", "work/d"), OK);
        assert.deepEqual(wasi.list(wasi.open("work").fd), ["a", "c", "d"]);
        for (const name of ["a", "c", "d"]) assert.equal(wasi.unlink("work/" + name), OK);
        assert.equal(wasi.rmdir("work"), OK);
        assert.equal(wasi.stat("work"), ENOENT);
    });
}
