{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs =
    { nixpkgs, ... }:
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
      static = pkgs.pkgsStatic;
      sysroot =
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
            printf 'GROUP ( libcurl-static.a %s )\n' "$(pkg-config --static --libs-only-l libcurl | sed 's/-lcurl //g')" > $out/usr/lib/libcurl.a
          '';
      clot = pkgs.stdenvNoCC.mkDerivation {
        name = "clot";
        src = ./compiler;
        nativeBuildInputs = [ blood ];
        BLOOD_MUSL_SYSROOT = sysroot;
        buildPhase = ''
          export HOME=$TMPDIR
          blood build --release --target x86_64-unknown-linux-musl -o clot
        '';
        installPhase = "install -Dm755 clot $out/bin/clot";
      };
      worktrees = pkgs.stdenvNoCC.mkDerivation {
        name = "clot-worktrees";
        src = ./host;
        nativeBuildInputs = [ blood ];
        buildPhase = ''
          export HOME=$TMPDIR
          blood build --release -o worktrees
        '';
        installPhase = "install -Dm755 worktrees $out/bin/worktrees";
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
          "clot:" "${pkgs.stdenv.hostPlatform.system} (static)" \
          "blood:" "${blood.version}" \
          "clang:" "${pkgs.clang.version}" \
          "tree-sitter:" "${pkgs.tree-sitter.version}"
      '';
      development = with pkgs; [
        devBlood
        worktrees
        clang
        gh
        git
        clot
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
    in
    {
      packages.x86_64-linux = {
        inherit blood sysroot worktrees;
        default = clot;
      };
      devShells.x86_64-linux.default = pkgs.mkShell {
        inherit shellHook;
        packages = development;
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
