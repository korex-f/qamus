{
  description = "qamus: English-French contextual bilingual dictionary for the terminal";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      lib = nixpkgs.lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "qamus";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;

          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./crates
              ./README.md
              (lib.fileset.fileFilter (file: lib.hasPrefix "LICENSE-" file.name) ./.)
            ];
          };

          cargoLock.lockFile = ./Cargo.lock;

          # Only the CLI is shipped; qamus-pack (the data-pack importer) is not.
          cargoBuildFlags = [
            "-p"
            "qamus"
          ];
          cargoTestFlags = [
            "-p"
            "qamus"
            "-p"
            "qamus-core"
          ];

          # Tests are offline (network tests are #[ignore]d). Cache and data
          # dirs follow XDG, so give them a writable HOME just in case.
          preCheck = ''
            export HOME=$TMPDIR
          '';

          # rusqlite is "bundled" and rustls uses aws-lc-sys; both compile C
          # through the stdenv compiler, so nothing extra is added here. If
          # aws-lc-sys turns out to need cmake or perl on some platform, add
          # them here (unverified guess, not needed as far as known).
          nativeBuildInputs = [ pkgs.installShellFiles ];

          # Completions and the man page come from the binary's own clap command.
          postInstall = lib.optionalString (pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform) ''
            installShellCompletion --cmd qamus \
              --bash <($out/bin/qamus completions bash) \
              --zsh <($out/bin/qamus completions zsh) \
              --fish <($out/bin/qamus completions fish)
            $out/bin/qamus manpage > qamus.1
            installManPage qamus.1
          '';

          meta = {
            description = "English-French contextual bilingual dictionary for the terminal";
            homepage = "https://github.com/korex-f/qamus";
            license = with lib.licenses; [
              mit
              asl20
            ];
            mainProgram = "qamus";
            platforms = systems;
          };
        };
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
            rust-analyzer
          ];
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt-rfc-style);
    };
}
