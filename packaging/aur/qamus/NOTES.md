# AUR `qamus`: packaging notes (draft)

This PKGBUILD builds the `qamus` binary from a source tag, following the
[Arch Rust package guidelines](https://wiki.archlinux.org/title/Rust_package_guidelines).

## Before the first publish

1. Tag a release: `git tag -s v0.1.0 && git push --tags`.
2. Replace `sha256sums=('SKIP')` with the real checksum: `updpkgsums`.
3. Fill in the `# Maintainer:` line with a contact address.
4. Build cleanly in a chroot: `extra-x86_64-build` (devtools), or at least
   `makepkg -sci` in a fresh clone.
5. Generate metadata: `makepkg --printsrcinfo > .SRCINFO` (commit both files
   to the AUR repo `ssh://aur@aur.archlinux.org/qamus.git`).

## namcap

`namcap` is not installed on the dev machine yet (`sudo pacman -S namcap`). Run:

```sh
namcap PKGBUILD
namcap qamus-0.1.0-1-x86_64.pkg.tar.zst
```

What to expect / check:

- **license**: `MIT OR Apache-2.0` is a valid SPDX expression, which pacman
  supports (RFC 0016). Both texts are installed to `/usr/share/licenses/qamus/`.
  MIT has to be installed anyway, because it embeds the copyright line.
- **depends**: the binary links only `glibc` and `libgcc_s` (`gcc-libs`).
  SQLite is compiled in (`rusqlite` `bundled` feature) and TLS is rustls, so
  there is **no** `sqlite` or `openssl` dependency. If namcap says
  `gcc-libs` is not needed, keep it anyway. That warning is a known false
  positive for Rust binaries that unwind.
- **makedepends**: `cargo` (provided by `rust` or `rustup`). A C compiler for
  bundled SQLite comes from `base-devel`, which is assumed.
- **ELF files outside /usr/lib**: none expected.
- **LTO**: `[profile.release]` sets `lto = "thin"`. makepkg's `!lto` option is
  not needed because Cargo controls LTO for Rust code. Add `options=('!lto')`
  only if the bundled C object fails to link under makepkg's global LTO
  flags.

## Related packages (later phases, see ROADMAP.md)

- `qamus-bin`: prebuilt binaries from GitHub Releases (Phase 6).
- `qamus-gtk`: GTK4 app (Phase 4).
- `qamus-omarchy`: Walker/Elephant provider + Hyprland keybind (Phase 3).
