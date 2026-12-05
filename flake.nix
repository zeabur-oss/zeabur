{
  description = "zeabur development environment";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    # Rust toolchains. rust-toolchain.toml sets the nightly; the locked revision must have its manifest.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # The zh-TW wording check (scripts/check-zh-tw.sh, `nix develop .#zh`). Upstream has no
    # release tags, so it is pinned to a commit; bump it here, to a commit at least seven days old
    # (the same delay as crates and web packages), then `nix flake lock`.
    zhtw-mcp = {
      url = "github:sysprog21/zhtw-mcp/37995816d042b58b3670a63fdd673cd556a2ce20";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Zeabur Catalog's source at the commit of zeabur-catalog-format in Cargo.toml, for the tests
    # that read its conformance cases and the chart corpus, and for its bundle (crosscheck.json).
    # Zeabur reads the catalog only from its API. A commit until catalog v0.7.0 is tagged.
    catalog = {
      url = "github:zeabur-oss/catalog/5cf51098881b9eefcbc957af9c34a6c419fbcaef";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.oss.follows = "oss";
    };
    # The base shell of every zeabur-oss repository (Bun, the release tools and the shared linters).
    oss = {
      url = "github:zeabur-oss/.github/1bdb22ba01423490b6faec5f029c18c7c4e979d7";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { self, ... }@inputs:

    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forEachSupportedSystem =
        f:
        inputs.nixpkgs.lib.genAttrs supportedSystems (
          system:
          f {
            inherit system;
            pkgs = import inputs.nixpkgs {
              inherit system;
              overlays = [
                inputs.rust-overlay.overlays.default
                inputs.self.overlays.default
              ];
            };
          }
        );
    in
    {
      overlays.default = final: prev: {
        # The nightly, components and targets of rust-toolchain.toml, the same file rustup reads.
        rustToolchain = final.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        # Nixpkgs has 2.12.4, whose RPM bundle refuses a pre-release version such as 0.3.0-beta.0
        # (tauri-apps/tauri#16336, fixed in 2.12.5). Drop this once nixpkgs-unstable has 2.12.5.
        cargo-tauri = prev.cargo-tauri.overrideAttrs (
          finalAttrs: _: {
            version = "2.12.6";
            src = final.fetchFromGitHub {
              owner = "tauri-apps";
              repo = "tauri";
              tag = "tauri-cli-v${finalAttrs.version}";
              hash = "sha256-GPmPwKloggoRL38BS1GVgkzsSG95zgmGPcJFnstR63s=";
            };
            cargoDeps = final.rustPlatform.fetchCargoVendor {
              inherit (finalAttrs) pname version src;
              hash = "sha256-gJyKD3SZUwv/sk3VFr9wkjzcaSkm0xV3mwzIBhrS8hY=";
            };
          }
        );
      };

      devShells = forEachSupportedSystem (
        { pkgs, system }:
        let
          # The static API of the catalog input (`ZEABUR_CATALOG_API`), the catalog the tests read.
          # `zeabur-catalog api` renders charts that helm fetches, so it cannot run in the nix
          # sandbox: the shell builds it once per catalog commit into the user's cache, the same
          # way as the catalog's scripts/ci/release.sh. It runs in a git checkout of the commit,
          # because the API records `git rev-parse HEAD`. Version 0.7.0 is the release it stands
          # for.
          # TODO: replace with the `api-v2.tar.gz` release input once catalog v0.7.0 is tagged.
          catalogApi = pkgs.writeShellApplication {
            name = "zeabur-catalog-api";
            runtimeInputs = [
              inputs.catalog.packages.${system}.zeabur-catalog
              pkgs.kubernetes-helm
              pkgs.git
              pkgs.coreutils
            ];
            text = ''
              rev=${inputs.catalog.rev}
              cache=''${XDG_CACHE_HOME:-$HOME/.cache}/zeabur/catalog-api
              dir=$cache/$rev
              if [[ ! -d $dir/v2 ]]; then
                echo "Building the API of Zeabur Catalog $rev into $dir" >&2
                mkdir -p "$cache"
                tmp=$(mktemp -d "$cache/.build.XXXXXX")
                trap 'rm -rf "$tmp"' EXIT
                git init -q "$tmp/src"
                git -C "$tmp/src" fetch -q --depth 1 https://github.com/zeabur-oss/catalog "$rev"
                git -C "$tmp/src" -c advice.detachedHead=false checkout -q FETCH_HEAD
                (cd "$tmp/src" && zeabur-catalog api --version 0.7.0 --out "$tmp/api") >&2
                rm -rf "$dir"
                mv "$tmp/api" "$dir"
              fi
              echo "$dir/v2"
            '';
          };
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ inputs.oss.devShells.${system}.base ];
            # The tests read the catalog API at compile time (`env!`). Without network on the
            # first run, the variable stays unset and the tests do not compile.
            shellHook = ''
              if api=$(${pkgs.lib.getExe catalogApi}); then
                export ZEABUR_CATALOG_API=$api
              else
                echo "zeabur: could not build the Zeabur Catalog API; ZEABUR_CATALOG_API is not set" >&2
              fi
            '';
            packages = with pkgs; [
              rustToolchain

              # Quality and supply chain
              cargo-deny
              cargo-nextest
              cargo-auditable
              cargo-cyclonedx
              # Pattern rules (scripts/ci/patterns.sh)
              ripgrep
              # Zeabur Proxy's parser fuzz target (crates/zeabur-proxy/fuzz)
              cargo-fuzz
              # Web interfaces (the Bun workspace: dependencies come from the root bun.lock)
              brotli
              # Documentation screenshots (scripts/docs-shots.sh)
              libavif

              # Kubernetes integration tests
              k3d
              kubectl

              # The in-cluster development cluster (scripts/dev-cluster.sh: a CA and certificates for
              # its host names)
              openssl

              # Zeabur's alert rules (crates/zeabur-catalog/src/zeabur.rs): vmalert-tool
              victoriametrics
            ];

            env = {
              # Required by rust-analyzer
              RUST_SRC_PATH = "${pkgs.rustToolchain}/lib/rustlib/src/rust/library";
              # Mozilla's CA bundle (MPL-2.0), copied into the image for outgoing TLS (Zeabur Identity's
              # discovery and token endpoints); pinned with nixpkgs.
              ZEABUR_CA_BUNDLE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
              # Zeabur Catalog's source at the commit in flake.lock (scripts/render-chart-corpus.sh,
              # the conformance tests).
              ZEABUR_CATALOG = "${inputs.catalog}";
              # The bundle of that commit (its crosscheck.json), built by the catalog's own flake.
              ZEABUR_CATALOG_BUNDLE = "${pkgs.runCommand "catalog-bundle" { } ''
                mkdir $out
                tar -xzf ${inputs.catalog.packages.${system}.release}/bundle.tar.gz -C $out
              ''}";
              # Browser tests (scripts/e2e-ui.sh) and screenshots (scripts/docs-shots.sh): Chromium
              # from nixpkgs, matching the @playwright/test version pinned in web/package.json
              # (playwright-driver.version).
              PLAYWRIGHT_BROWSERS_PATH = "${pkgs.playwright-driver.browsers-chromium}";
            }
            // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux (
              # Static musl builds of the host architecture: aws-lc-sys must be compiled against musl
              # headers, not glibc ones (else `__isoc23_strtol`, `__memcpy_chk`... are undefined).
              let
                muslCc = pkgs.pkgsStatic.stdenv.cc;
                bin = "${muslCc}/bin/${muslCc.targetPrefix}";
                triple = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}_unknown_linux_musl";
              in
              {
                "CC_${triple}" = "${bin}cc";
                "AR_${triple}" = "${bin}ar";
                "CARGO_TARGET_${pkgs.lib.toUpper triple}_LINKER" = "${bin}cc";
                PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "true";
                # Chromium's fonts. nixpkgs gives it none and a Linux runner has no Chinese font, so
                # zh-TW and zh-CN text would show as boxes. Noto Sans CJK (OFL-1.1) is the Linux font
                # the design system names for Chinese; on macOS Chromium uses PingFang.
                FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.noto-fonts-cjk-sans ]; };
              }
            );
          };

          # The desktop app (desktop/, scripts/ci/desktop.sh): the default shell, the Tauri CLI
          # that bundles the app (`cargo tauri build`), and on Linux the GTK 3 and WebKitGTK
          # libraries that Tauri links. They stay out of the default shell that every other CI job
          # enters.
          desktop = self.devShells.${system}.default.overrideAttrs (old: {
            nativeBuildInputs =
              old.nativeBuildInputs
              ++ [ pkgs.cargo-tauri ]
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.pkg-config ];
            buildInputs =
              old.buildInputs
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (
                with pkgs;
                [
                  webkitgtk_4_1
                  gtk3
                  libsoup_3
                  dbus
                  libx11
                ]
              );
          });

          # Only for the zh-TW wording check: zhtw-mcp builds from source, so it stays out of the
          # default shell that every other CI job enters.
          zh = pkgs.mkShell {
            inputsFrom = [ inputs.oss.devShells.${system}.base ];
            packages = [ inputs.zhtw-mcp.packages.${system}.zhtw-mcp ];
          };
        }
      );

      # zhtw-mcp on its own, so CI can key a cache on its derivation (`.#zhtw-mcp.drvPath`).
      packages = forEachSupportedSystem (
        { system, ... }: { inherit (inputs.zhtw-mcp.packages.${system}) zhtw-mcp; }
      );

      # `nix run .#dev-cluster -- up`: scripts/dev-cluster.sh of the checkout it runs in, not of
      # the flake's copy in the store.
      apps = forEachSupportedSystem (
        { pkgs, ... }:
        {
          dev-cluster = {
            type = "app";
            meta.description = "A k3d cluster with Zeabur Identity and Zeabur";
            program = pkgs.lib.getExe (
              pkgs.writeShellApplication {
                name = "dev-cluster";
                runtimeInputs = [ pkgs.git ];
                text = ''exec "$(git rev-parse --show-toplevel)/scripts/dev-cluster.sh" "$@"'';
              }
            );
          };
        }
      );

      formatter = forEachSupportedSystem ({ pkgs, ... }: pkgs.nixfmt);
    };
}
