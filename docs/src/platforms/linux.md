# Linux

A program without windows needs nothing special on Linux. With [`perry/ui`](../ui/overview.md) it uses GTK 4.10 or
later, and you need the development files of a few libraries to build it:

```bash
# Ubuntu, Debian
sudo apt install libgtk-4-dev libshumate-dev libgstreamer1.0-dev libwebkitgtk-6.0-dev

# Fedora
sudo dnf install gtk4-devel libshumate-devel gstreamer1-devel gstreamer1-plugins-base-devel webkitgtk6.0-devel

# Arch
sudo pacman -S gtk4 libshumate gstreamer gst-plugins-base webkitgtk-6.0
```

```bash
perry compile app.ts -o app
./app
```

The computers that run the app need the same libraries, without the development files.

A fully static program (`--target linux-musl`) cannot have windows.

## Good to know

- **Settings** (`preferencesSet`) are a file for each program in `~/.config/perry`.
- **The keychain** is a file for each program in `~/.local/share/perry`. **It is not encrypted.**
- A [toolbar](../ui/menus.md) replaces the title bar of the window.
- The system chooses where a window opens; a program cannot.
- Missing: `Table`, `TabBar`, `PdfView`, photo picker, location and scheduled notifications.
