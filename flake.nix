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
      mkSysroot =
        static:
        pkgs.runCommand "clot-musl"
          {
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ static.curl.dev ];
          }
          ''
            mkdir -p $out/usr/lib
            mkdir $out/usr/include
            cp -R ${static.stdenv.cc.libc.dev}/include/. $out/usr/include/
            cp -R ${static.curl.dev}/include/curl $out/usr/include/
            cp ${static.stdenv.cc.libc}/lib/*.{a,o} $out/usr/lib/
            for dir in $(pkg-config --static --libs-only-L libcurl) -L${static.brotli.lib}/lib -L${static.libunistring}/lib; do
              for file in "''${dir#-L}"/*.a; do
                if [[ -f $file ]]; then cp -n "$file" $out/usr/lib/; fi
              done
            done
            mv $out/usr/lib/libcurl{,-static}.a
            pkg-config --static --libs-only-l libcurl | sed 's/-lcurl /-lcurl-static /g' > $out/usr/lib/curl-libs
          '';
      sysroot = mkSysroot pkgs.pkgsStatic;
      sdk = nixpkgs.legacyPackages.aarch64-darwin.apple-sdk_15.src;
      crossCC =
        flags:
        pkgs.writeShellScript "clang" ''
          exec ${pkgs.llvmPackages.clang-unwrapped}/bin/clang -fuse-ld=lld -B${pkgs.llvmPackages.lld}/bin ${flags} "$@"
        '';
      mkLinux =
        arch: root:
        pkgs.stdenvNoCC.mkDerivation {
          name = "clot";
          src = ./compiler;
          nativeBuildInputs = [ blood ];
          BLOOD_MUSL_SYSROOT = root;
          BLOOD_CC = pkgs.writeShellScript "clang" ''
            args=()
            for arg in "$@"; do
              case "$arg" in
                -lcurl)
                  read -ra libs < ${root}/usr/lib/curl-libs
                  args+=("''${libs[@]}")
                  continue ;;
                -c|-E|-S|-M|-MM|-fsyntax-only) exec ${pkgs.llvmPackages.clang-unwrapped}/bin/clang "$@" ;;
                --sysroot=*|--|-march=*|-Wl,-z,nopack-relative-relocs|-Wl,--push-state|-Wl,--pop-state|-Wl,--push-state,--as-needed) continue ;;
              esac
              args+=("''${arg/-unknown-linux-musl/-linux-musl}")
            done
            exec ${pkgs.zig_0_15}/bin/zig cc -L${root}/usr/lib "''${args[@]}"
          '';
          dontStrip = true;
          buildPhase = ''
            export HOME=$TMPDIR
            blood build --release --target ${arch}-unknown-linux-musl -o clot
          '';
          installPhase = "install -Dm755 clot $out/bin/clot";
        };
      mkMac =
        arch:
        pkgs.stdenvNoCC.mkDerivation {
          name = "clot-macos-${arch}";
          src = ./compiler;
          nativeBuildInputs = [ blood ];
          BLOOD_CC = crossCC "-isysroot ${sdk} -Wl,-adhoc_codesign";
          SDKROOT = sdk;
          dontFixup = true;
          buildPhase = ''
            export HOME=$TMPDIR
            blood build --release --target ${arch}-apple-darwin -o clot
          '';
          installPhase = "install -Dm755 clot $out/bin/clot";
        };
      clot = mkLinux "x86_64" sysroot;
      benchmarkSandbox =
        pkgs.runCommand "comparison-sandbox" { nativeBuildInputs = [ pkgs.makeWrapper ]; }
          ''
            makeWrapper ${pkgs.bubblewrap}/bin/bwrap $out/bin/sandbox \
              --add-flags '--unshare-all --share-net --die-with-parent --new-session --clearenv' \
              --add-flags '--ro-bind /nix/store /nix/store --proc /proc --dev /dev --tmpfs /tmp' \
              --add-flags '--ro-bind /etc/resolv.conf /etc/resolv.conf --ro-bind /etc/hosts /etc/hosts' \
              --add-flags '--setenv HOME /tmp --setenv CARGO_HOME /app/tmp/cargo' \
              --add-flags '--setenv SSL_CERT_FILE ${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt' \
              --add-flags '--symlink ${pkgs.bash}/bin/bash /bin/sh --setenv PATH "$PATH"' \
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
          "blood:" "${blood.version}" \
          "clang:" "${pkgs.clang.version}" \
          "tree-sitter:" "${pkgs.tree-sitter.version}"
        if command -v clot >/dev/null; then
          printf "  %-15s %s\n" "clot:" "$(command -v clot)"
        fi
      '';
      development = with pkgs; [
        devBlood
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
        inherit blood sysroot;
        source = clot;
        release = pkgs.linkFarm "clot-release" {
          clot-linux-x86_64 = "${clot-linux-x86_64}/bin/clot";
          clot-linux-aarch64 = "${clot-linux-aarch64}/bin/clot";
          clot-macos-x86_64 = "${clot-macos-x86_64}/bin/clot";
          clot-macos-aarch64 = "${clot-macos-aarch64}/bin/clot";
        };
        clot-macos-aarch64 = mkMac "aarch64";
        clot-macos-x86_64 = mkMac "x86_64";
        clot-linux-x86_64 = clot;
        clot-linux-aarch64 = mkLinux "aarch64" (mkSysroot nixpkgs.legacyPackages.aarch64-linux.pkgsStatic);
      };
    in
    {
      packages = builtins.mapAttrs (
        system: _:
        { default = binary system; } // pkgs.lib.optionalAttrs (system == "x86_64-linux") sourcePackages
      ) manifest.platforms;
      devShells.x86_64-linux.default = pkgs.mkShell {
        inherit shellHook;
        packages = development;
      };
      devShells.x86_64-linux.ci = pkgs.mkShell {
        inherit shellHook;
        packages = development ++ [ clot ];
      };
      devShells.x86_64-linux.bench = pkgs.mkShell {
        shellHook = shellHook + ''
          printf "  %-15s %s\n" \
            "ocaml:" "${pkgs.ocaml.version}" \
            "rustc:" "${pkgs.rustc.version}" \
            "hyperfine:" "${pkgs.hyperfine.version}"
        '';
        packages =
          development
          ++ (with pkgs; [
            benchmarkSandbox
            ocaml
            cargo
            rustc
          ]);
      };
    };
}
