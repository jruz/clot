{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  inputs.intelMac.url = "github:NixOS/nixpkgs/nixpkgs-26.05-darwin";
  outputs =
    { nixpkgs, intelMac, ... }:
    let
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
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
      project = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;
      mkClot =
        host:
        host.rustPlatform.buildRustPackage {
          pname = project.name;
          inherit (project) version;
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./src
            ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          doCheck = false;
          nativeBuildInputs = pkgs.lib.optional host.stdenv.hostPlatform.isStatic host.buildPackages.pkg-config;
          buildInputs = pkgs.lib.optionals host.stdenv.hostPlatform.isLinux [ host.curl ];
          preBuild = pkgs.lib.optionalString host.stdenv.hostPlatform.isStatic ''
            for flag in $(pkg-config --static --libs libcurl); do
              export RUSTFLAGS="$RUSTFLAGS -C link-arg=$flag"
            done
          '';
          dontFixup = host.stdenv.hostPlatform.isDarwin;
          meta.mainProgram = "clot";
        };
      clot = mkClot pkgs;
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
      shellHook = ''
        echo "Clot Development Shell"
        echo "────────────────────────────────"
        printf "  %-15s %s\n" \
          "channel:" "nixos-${pkgs.lib.trivial.release}" \
          "cargo:" "${pkgs.cargo.version}" \
          "clang:" "${pkgs.clang.version}" \
          "tree-sitter:" "${pkgs.tree-sitter.version}"
        if command -v clot >/dev/null; then
          printf "  %-15s %s\n" "clot:" "$(command -v clot)"
        fi
      '';
      cargoEnv = ''
        export CLOT_CURL_LIB=${pkgs.curl.out}/lib
      '';
      development = with pkgs; [
        cargo
        rustc
        curl
        curl.dev
        benchmarkSandbox
        clang
        gh
        git
        llvmPackages.llvm
        jq
        openssl
        ripgrep
        fd
        nixfmt
        tree-sitter
        hyperfine
        time
        tinycc
        binutils
      ];
      manifest = builtins.fromJSON (builtins.readFile ./release.json);
      binary =
        system:
        let
          packages = if system == "x86_64-darwin" then intelMac else nixpkgs;
          host = packages.legacyPackages.${system};
          platform = manifest.platforms.${system};
        in
        host.stdenvNoCC.mkDerivation {
          pname = "clot";
          inherit (manifest) version;
          src = host.fetchurl {
            url = "https://github.com/jruz/clot/releases/download/v${manifest.version}/${platform.asset}";
            inherit (platform) hash;
          };
          dontUnpack = true;
          dontFixup = true;
          installPhase = ''
            install -Dm755 "$src" "$out/bin/clot"
          '';
          meta = {
            mainProgram = "clot";
            platforms = builtins.attrNames manifest.platforms;
            sourceProvenance = [ host.lib.sourceTypes.binaryNativeCode ];
          };
        };
      sourcePackages = rec {
        source = clot;
        release = pkgs.linkFarm "clot-release" {
          clot-linux-x86_64 = "${clot-linux-x86_64}/bin/clot";
          clot-linux-aarch64 = "${clot-linux-aarch64}/bin/clot";
          clot-macos-x86_64 = "${clot-macos-x86_64}/bin/clot";
          clot-macos-aarch64 = "${clot-macos-aarch64}/bin/clot";
        };
        clot-macos-aarch64 = mkClot nixpkgs.legacyPackages.aarch64-darwin;
        clot-macos-x86_64 = mkClot intelMac.legacyPackages.x86_64-darwin;
        clot-linux-x86_64 = mkClot pkgs.pkgsStatic;
        clot-linux-aarch64 = mkClot pkgs.pkgsCross.aarch64-multiplatform.pkgsStatic;
      };
    in
    {
      packages = builtins.mapAttrs (
        system: _:
        { default = binary system; } // pkgs.lib.optionalAttrs (system == "x86_64-linux") sourcePackages
      ) manifest.platforms;
      devShells.x86_64-linux.default = pkgs.mkShell {
        shellHook = shellHook + cargoEnv;
        packages = development ++ [
          pkgs.rustfmt
          pkgs.clippy
        ];
      };
      devShells.x86_64-linux.ci = pkgs.mkShell {
        shellHook = shellHook + cargoEnv;
        packages = development ++ [
          pkgs.rustfmt
          pkgs.clippy
          clot
        ];
      };
      devShells.x86_64-linux.rust = pkgs.mkShell {
        shellHook = shellHook + cargoEnv;
        packages = development;
      };
      devShells.x86_64-linux.bench = pkgs.mkShell {
        shellHook =
          shellHook
          + cargoEnv
          + ''
            printf "  %-15s %s\n" \
              "ocaml:" "${pkgs.ocaml.version}" \
              "rustc:" "${pkgs.rustc.version}" \
              "hyperfine:" "${pkgs.hyperfine.version}"
          '';
        packages =
          development
          ++ (with pkgs; [
            devBlood
            ocaml
          ]);
      };
    };
}
