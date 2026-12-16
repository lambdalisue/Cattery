{
  description = "A GUI terminal app built on the felis terminal daemon";

  nixConfig = {
    extra-substituters = [ "https://cattery.cachix.org" ];
    extra-trusted-public-keys = [ "cattery.cachix.org-1:frzBm72XcypYioWUU6wTLUlTJHQKLLN7cnaLMos4WqE=" ];
  };

  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz";
    rust-overlay = {
      url = "git+https://github.com/oxalica/rust-overlay?shallow=1";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
    nix-github-release = {
      url = "github:lambdalisue/nix-github-release/v0.1.3";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      crane,
      nix-github-release,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system);
      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
      # What winit, wgpu and felis's font lookup open at run time on Linux.
      # They are absent from the binary's needed libraries, so an rpath does
      # not find them.
      openedFor =
        pkgs:
        pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
          pkgs.fontconfig
          pkgs.vulkan-loader
          pkgs.libGL
          pkgs.libxkbcommon
          pkgs.wayland
          pkgs.libx11
          pkgs.libxcursor
          pkgs.libxi
          pkgs.libxrandr
          pkgs.libxcb
        ];
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          inherit (pkgs) lib;
          rust = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
          craneLib = (crane.mkLib pkgs).overrideToolchain (_: rust);
          # The tag this flake was fetched at, from VERSION; see
          # github:lambdalisue/nix-github-release.
          version = nix-github-release.lib.version { inherit self; };
          build = {
            pname = "cattery";
            # Cargo.toml's placeholder, so the dependency layer stays cached
            # across releases; the package itself is stamped with the version.
            version = "0.0.0";
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [
                ./Cargo.toml
                ./Cargo.lock
                ./assets
                ./LICENSE
                ./THIRD-PARTY-LICENSES.txt
                ./crates
                ./scripts/icns.pl
                ./scripts/macos-app.sh
              ];
            };
            strictDeps = true;
            nativeBuildInputs = [
              pkgs.pkg-config
              pkgs.makeWrapper
            ];
            buildInputs = lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ];
            # The tests run in CI and with `just test`.
            doCheck = false;
          };
          cattery = craneLib.buildPackage (
            nix-github-release.lib.stampCargo { inherit pkgs version; } (
              build
              // {
                cargoArtifacts = craneLib.buildDepsOnly build;
                # The licences of Cattery, of the themes and the font it ships
                # and of the crates it is built from go with it, as they are
                # built into it.
                postInstall = ''
                  licenses="$out/share/licenses/cattery"
                  install -Dm644 LICENSE "$licenses/LICENSE"
                  install -Dm644 THIRD-PARTY-LICENSES.txt "$licenses/THIRD-PARTY-LICENSES.txt"
                  install -Dm644 crates/cattery/themes/README.md "$licenses/themes/README.md"
                  install -Dm644 -t "$licenses/themes/LICENSES" crates/cattery/themes/LICENSES/*
                  install -Dm644 crates/cattery/fonts/README.md "$licenses/fonts/README.md"
                  install -Dm644 -t "$licenses/fonts/LICENSES" crates/cattery/fonts/LICENSES/*
                ''
                # On macOS, Cattery is an app: the Dock, Finder and Launchpad
                # show it by its bundle's name and icon, and its windows'
                # menu bar is named after it. The release bundle is made by
                # the same script.
                + lib.optionalString pkgs.stdenv.hostPlatform.isDarwin ''
                  bash scripts/macos-app.sh "$out/bin/cattery" "${version}" "$out/Applications/Cattery.app"
                  app="$out/Applications/Cattery.app/Contents"
                  # The executable on PATH is the app's, so a daemon it
                  # starts is the same build as the app's windows.
                  ln -sf "$app/MacOS/cattery" "$out/bin/cattery"
                ''
                + lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
                  icons="$out/share/icons/hicolor"
                  install -Dm644 assets/logo/cattery-icon-dark-512.png "$icons/512x512/apps/cattery.png"
                  install -Dm644 assets/logo/cattery-icon-dark.svg "$icons/scalable/apps/cattery.svg"
                '';
                desktopItems = lib.optionals pkgs.stdenv.hostPlatform.isLinux [
                  (pkgs.makeDesktopItem {
                    name = "cattery";
                    desktopName = "Cattery";
                    exec = "cattery";
                    icon = "cattery";
                    categories = [
                      "System"
                      "TerminalEmulator"
                    ];
                    # The app id in crates/cattery/src/identity.rs.
                    startupWMClass = "cattery";
                  })
                ];
                nativeBuildInputs =
                  build.nativeBuildInputs
                  ++ lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.resvg ]
                  ++ lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.copyDesktopItems ];
                postFixup = lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
                  wrapProgram "$out/bin/cattery" \
                    --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath (openedFor pkgs)}" \
                    --prefix PATH : "${lib.makeBinPath [ pkgs.ncurses ]}"
                '';
              }
            )
          );
        in
        {
          inherit cattery;
          default = cattery;
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          rust = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        in
        {
          # Compile and link Apple silicon targets on Linux; execution and
          # platform packaging stay in the manual native workflow.
          cross = pkgs.mkShell {
            packages = [
              (rust.override { targets = [ "aarch64-apple-darwin" ]; })
              pkgs.cargo-zigbuild
              pkgs.just
            ];
            MACOSX_DEPLOYMENT_TARGET = "12.0";
            SDKROOT = pkgs.runCommand "macos-sdk-26.1" { } ''
              mkdir -p "$out"
              tar -xJf ${
                pkgs.fetchurl {
                  url = "https://github.com/joseluisq/macosx-sdks/releases/download/26.1/MacOSX26.1.sdk.tar.xz";
                  sha256 = "beee7212d265a6d2867d0236cc069314b38d5fb3486a6515734e76fa210c784c";
                }
              } --strip-components=1 -C "$out"
            '';
          };
          default = pkgs.mkShell {
            # Say why each package beyond these is here.
            packages = [
              rust
              pkgs.just
              # Finds the libraries felis's font shaping links against.
              pkgs.pkg-config
              # Renders the icon's PNGs from its SVG (scripts/icon.sh).
              pkgs.resvg
              # Writes the licences of the crates Cattery is built from
              # (just licenses).
              pkgs.cargo-about
            ]
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ]
            # tic compiles the terminfo entry sessions use, which macOS has.
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.ncurses ];
            # So `cargo run` opens a window, as the package's wrapper does.
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (openedFor pkgs);
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
