# AUR `qamus`: packaging notes

This PKGBUILD builds the `qamus` binary from a source tag, following the
[Arch Rust package guidelines](https://wiki.archlinux.org/title/Rust_package_guidelines).

## Remaining publish steps

1. Fill in the `# Maintainer:` line with a contact address.
2. Tag a release and push the tag: `git tag -s v0.1.0 && git push origin v0.1.0`.
3. Replace `sha256sums=('SKIP')` with the real checksum: `updpkgsums`.
4. Generate metadata: `makepkg --printsrcinfo > .SRCINFO`.
5. Run `namcap PKGBUILD` and `namcap qamus-0.1.0-1-x86_64.pkg.tar.zst`.
6. Push `PKGBUILD` and `.SRCINFO` to `ssh://aur@aur.archlinux.org/qamus.git`.

## namcap

`namcap` is not installed on the dev machine yet (`sudo pacman -S namcap`).

- **license**: `MIT OR Apache-2.0` is a valid SPDX expression, which pacman
  supports (RFC 0016). Both texts are installed to `/usr/share/licenses/qamus/`.
- **depends**: the binary links only libc, libm and `libgcc_s`. On Arch the
  `libgcc_s` library now comes from the split `libgcc` package, not `gcc-libs`.
  With `depends=('libgcc' 'glibc')` namcap should be clean. SQLite is compiled
  in (`rusqlite` `bundled`). TLS is rustls with the C crypto from `aws-lc-sys`,
  which is built from source and statically linked. It is not openssl, so there
  is no runtime dependency for it.
- **makedepends**: `cargo` (provided by `rust` or `rustup`). The C compiler for
  bundled SQLite and aws-lc-sys comes from `base-devel`, which is assumed.
- **ELF files outside /usr/lib**: none expected.

## LTO

`options=('!lto')` is required. makepkg's global `-flto` turned the
`aws-lc-sys` C objects (rustls uses aws-lc-rs) into LTO bitcode, and the Rust
link then failed with undefined `aws_lc_0_47_0_*` symbols.

## Tested (2026-12-08)

- Built with makepkg from a `git archive --prefix=qamus-0.1.0/` tarball of
  HEAD, which mimics the GitHub tag archive. It took about 5 minutes, with all
  workspace tests passing in `check()`.
- The package is 3.2 MB (7.1 MiB installed): `/usr/bin/qamus`, the README and
  both licences. A `qamus-debug` split package is created only if the
  user's makepkg.conf enables debug.
- The binary links only libc, libm and libgcc_s.
- Installed with `pacman -U` on Arch/Omarchy.
- `qamus data install en-fr` from the published `packs` release worked, but
  took 24 minutes on a 54 KB/s connection. That prompted the progress display.
- Lookups, the pager (`less -FRX` on a TTY), NO_COLOR, piped output, `--json`,
  exit codes, `--about` and `cache stats` all passed.

## Related packages

Planned, see "Next" in ROADMAP.md: `qamus-bin` (prebuilt binaries from GitHub
Releases), `qamus-gtk` (GTK4 app) and `qamus-omarchy` (Walker/Elephant
provider and Hyprland keybind).

## Status (2026-12-08)

Ready to publish, blocked only on an AUR account: AUR account creation is temporarily closed.
`v0.1.1` is tagged and pushed (`v0.1.0` before it); the PKGBUILD has the real sha256 of the GitHub tag tarball and
the `.SRCINFO` next to it is current. `makepkg` from the real tarball took about 6 minutes, all
tests passed, and `namcap` reported nothing for the PKGBUILD or the package. When an account
exists: add the SSH key at aur.archlinux.org, then
`git clone ssh://aur@aur.archlinux.org/qamus.git`, copy `PKGBUILD` and `.SRCINFO` in, commit, push.

## Completions and man page

`package()` runs the built binary to install bash, zsh and fish completions and
`qamus.1` (`qamus completions <shell>`, `qamus manpage`). This needs a source
tag that contains those subcommands, so it ships with the next release: when
tagging it, bump `pkgver`, run `updpkgsums` and regenerate `.SRCINFO`. The
current `0.1.1` tag does not have them, so do not build this PKGBUILD against
it. makepkg compresses the man page itself.
