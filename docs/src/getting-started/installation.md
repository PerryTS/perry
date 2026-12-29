# Installation

This page installs Perry on macOS, Linux or Windows and checks that it works. Perry
needs a linker on the computer; the rest comes with it.

## 1. Install a linker

| System | Command |
|---|---|
| macOS | `xcode-select --install` |
| Debian, Ubuntu | `sudo apt install build-essential` |
| Fedora, RHEL | `sudo dnf install gcc gcc-c++ glibc-devel` |
| Arch | `sudo pacman -S base-devel gcc` |
| openSUSE | `sudo zypper install -t pattern devel_basis` |
| Alpine | `sudo apk add build-base` |
| Void | `sudo xbps-install -S base-devel` |
| Windows | `winget install LLVM.LLVM`, and after step 2 `perry setup windows` |

On Windows you can use the Visual Studio Build Tools instead, with the workload "Desktop
development with C++". Both ways are described in [Windows](../platforms/windows.md).

## 2. Install Perry

With npm, on any system (Node.js 16 or newer):

```bash
npm install -g @perryts/perry
```

Or with the package manager of the system:

```bash
brew install perryts/perry/perry        # macOS
winget install PerryTS.Perry            # Windows
```

```bash
# Debian and Ubuntu
curl -fsSL https://perryts.github.io/perry-apt/perry.gpg.pub | sudo gpg --dearmor -o /usr/share/keyrings/perry.gpg
echo "deb [signed-by=/usr/share/keyrings/perry.gpg] https://perryts.github.io/perry-apt stable main" | sudo tee /etc/apt/sources.list.d/perry.list
sudo apt update && sudo apt install perry
```

To keep the version of Perry with a project, install it there: `npm install @perryts/perry`,
then `npx perry compile src/main.ts -o app`.

There are builds for macOS (Apple silicon and Intel), Linux (x86-64 and ARM64, glibc and
musl) and Windows (x86-64). To build Perry yourself, see
[Building from source](../contributing/building.md).

## 3. Check it

```bash
perry doctor
```

It names what is missing. When everything is there, go on to
[your first program](hello-world.md).

## Update

| Installed with | Update with |
|---|---|
| npm | `npm install -g @perryts/perry@latest` |
| Homebrew | `brew upgrade perryts/perry/perry` |
| apt | `sudo apt update && sudo apt install --only-upgrade perry` |
| winget | `winget upgrade PerryTS.Perry` |
| an archive or the install script | `perry update` |

`perry update` names the right command if a package manager installed Perry. See
[Updates](../cli/updates.md).

## Parts that Perry downloads later

Some programs need libraries that are not in the first install. Perry downloads each one
the first time a program needs it, checks its signature and keeps it in `~/.perry`.

| The program uses | To install it before | npm package |
|---|---|---|
| `perry/ui` | `perry target add --ui` | `@perryts/perry-ui-<triple>` |
| `WebAssembly` | `perry target add --wasm-host` | `@perryts/perry-wasm-host-<triple>` |
| native modules such as `node:http`, `zlib` or `bcrypt` | `perry target add --ext` | `@perryts/perry-ext-<triple>` |
| `--target android`, `ios`, `wasi` and so on | `perry target add <target>` | `@perryts/perry-target-<triple>` |

Install an npm package in exactly the version of Perry. With `PERRY_NO_AUTO_FETCH=1` Perry
downloads nothing and tells you what is missing. A Perry that you built yourself cannot
check a download; it names the `cargo build` command instead. `perry target list --verify`
checks what is installed.

A Linux program with windows also needs the GTK4 development libraries, see
[Linux](../platforms/linux.md).

## Older Linux systems

The glibc builds need glibc 2.31 or newer, for example Ubuntu 20.04, Debian 11 or RHEL 9.
On an older system the install script takes the static musl build, which runs anywhere.
With npm, install it once by hand:

```bash
npm install --force @perryts/perry-linux-x64-musl     # or perry-linux-arm64-musl
```

It makes the same programs, except that it cannot build for `perry/ui`.

## When Perry needs clang

A normal compile needs no clang. [`--embed`](../cli/embedding.md) on Windows does, and so
does the external backend (`PERRY_LLVM_INPROCESS=0`). It must be version 15 or newer. Perry
takes the path in `PERRY_LLVM_CLANG`, then `clang` or `clang-<N>` on `PATH`, then the usual
LLVM directories.
