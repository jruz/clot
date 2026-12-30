{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs?ref=nixos-26.05";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      rust-overlay,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };
        rust = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rust;
          rustc = rust;
        };
        cargoToml = fromTOML (builtins.readFile ./Cargo.toml);
        rustVersion = (fromTOML (builtins.readFile ./rust-toolchain.toml)).toolchain.channel;
        projectName = cargoToml.package.name;
        revision = self.rev or "dirty";
        release = builtins.fromJSON (builtins.readFile ./release.json);
        platform = release.platforms.${system};
        bloodTag = "v0.0.26";
        bloodHash = "48d8559540831112ae35d5699db990eec5176566eee8e3ac29505fd34e62c1e6";
        blood = pkgs.stdenvNoCC.mkDerivation rec {
          pname = "blood";
          version = pkgs.lib.removePrefix "v" bloodTag;
          src = pkgs.fetchurl {
            url = "https://github.com/anomalyco/blood/releases/download/${bloodTag}/blood-${version}-linux-x86_64.tar.gz";
            sha256 = bloodHash;
          };
          sourceRoot = ".";
          nativeBuildInputs = [
            pkgs.autoPatchelfHook
            pkgs.makeWrapper
          ];
          buildInputs = [ pkgs.stdenv.cc.cc.lib ];
          dontStrip = true;
          installPhase = ''
            mkdir -p "$out/libexec/blood"
            cp -a ./* "$out/libexec/blood/"
            makeWrapper "$out/libexec/blood/blood" "$out/bin/blood" --prefix PATH : ${pkgs.clang}/bin
          '';
        };
        benchmarkSandbox =
          pkgs.runCommand "comparison-sandbox" { nativeBuildInputs = [ pkgs.makeWrapper ]; }
            ''
              makeWrapper ${pkgs.bubblewrap}/bin/bwrap $out/bin/sandbox \
                --add-flags '--unshare-all --share-net --die-with-parent --new-session --clearenv' \
                --add-flags '--ro-bind /nix/store /nix/store --proc /proc --dev /dev --tmpfs /tmp' \
                --add-flags '--ro-bind /etc/resolv.conf /etc/resolv.conf --ro-bind /etc/hosts /etc/hosts' \
                --add-flags '--setenv HOME /tmp --setenv CARGO_HOME /app/tmp/cargo' \
                --add-flags '--setenv SSL_CERT_FILE ${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt' \
                --add-flags '--symlink ${pkgs.bash}/bin/bash /bin/sh --symlink ${pkgs.coreutils}/bin/env /usr/bin/env --setenv PATH "$PATH"' \
                --add-flags '--ro-bind "$PWD" /app --bind "$PWD/tmp" /app/tmp --chdir /app --'
            '';
        devBlood = pkgs.runCommand "clot-dev-blood" { nativeBuildInputs = [ pkgs.makeWrapper ]; } ''
          makeWrapper ${pkgs.clang}/bin/clang $out/libexec/clang \
            --add-flags '-I${pkgs.curl.dev}/include -L${pkgs.curl.out}/lib'
          ln -s clang $out/libexec/clang-${pkgs.lib.versions.major pkgs.clang.version}
          makeWrapper ${blood}/libexec/blood/blood $out/bin/blood --prefix PATH : $out/libexec
        '';
        sandbox = pkgs.writeShellScriptBin "sandbox" ''
          export PATH=${
            pkgs.lib.makeBinPath [
              pkgs.docker-client
              pkgs.git
              pkgs.coreutils
            ]
          }:"$PATH"
          exec ${pkgs.nushell}/bin/nu ${./scripts/sandbox.nu} "$@"
        '';
      in
      {
        packages.default = pkgs.stdenvNoCC.mkDerivation {
          pname = projectName;
          inherit (release) version;
          src = pkgs.fetchurl {
            url = "https://github.com/jruz/${projectName}/releases/download/v${release.version}/${platform.asset}";
            inherit (platform) hash;
          };
          dontUnpack = true;
          dontStrip = true;
          installPhase = ''
            runHook preInstall
            install -Dm755 "$src" "$out/bin/${projectName}"
            install -Dm644 ${./LICENSE} "$out/share/licenses/${projectName}/LICENSE"
            runHook postInstall
          '';
          meta = {
            mainProgram = projectName;
            license = pkgs.lib.licenses.eupl12;
            platforms = builtins.attrNames release.platforms;
          };
        };

        packages.source = rustPlatform.buildRustPackage {
          pname = projectName;
          inherit (cargoToml.package) version;
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          postInstall = ''
            install -Dm644 ${./LICENSE} "$out/share/licenses/${projectName}/LICENSE"
          '';
          meta = {
            mainProgram = projectName;
            license = pkgs.lib.licenses.eupl12;
          };
          REVISION = revision;
          CARGO_HOME = "$TMPDIR";
          doCheck = false;
          nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.isLinux [ pkgs.mold ];
          buildInputs = pkgs.lib.optionals pkgs.stdenv.isDarwin [ pkgs.libiconv ];
        };

        devShells.bench = pkgs.mkShell {
          packages = with pkgs; [ benchmarkSandbox cargo rustc devBlood ocaml clang hyperfine time tinycc git ];
        };
        devShells.default = pkgs.mkShell {
          packages = with pkgs; [
            rcodesign
            jq
            llvmPackages.llvm
            tree-sitter
            tinycc
            hyperfine
            fd
            flock
            gh
            git
            just
            nushell
            oxfmt
            podman
            ripgrep
            sandbox
          ];

          shellHook = ''
            echo ""
            echo "  Development Shell"
            echo "  ─────────────────"
            echo "  nixpkgs      ${pkgs.lib.trivial.release}"
            echo "  rust         ${rustVersion} (docker)"
            echo ""
          '';
        };
      }
    );
}
