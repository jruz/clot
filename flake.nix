{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs =
    { nixpkgs, ... }:
    let
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      host = pkgs.stdenv.mkDerivation {
        name = "clot-host";
        src = ./host;
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = with pkgs; [
          glib
          json_c
          libyaml
        ];
        buildPhase = ''
          flags=(-std=gnu17 -Wall -Wextra -Werror -DGIT='"${pkgs.git}/bin/git"')
          $CC "''${flags[@]}" -DDOCKER='"${pkgs.docker-client}/bin/docker"' \
            sandbox.c mounts.c process.c -o sandbox $(pkg-config --cflags --libs gio-2.0 json-c yaml-0.1)
          $CC "''${flags[@]}" -DJUST='"${pkgs.just}/bin/just"' \
            worktrees.c process.c -o worktrees $(pkg-config --cflags --libs glib-2.0)
        '';
        installPhase = ''
          install -Dt "$out/bin" sandbox worktrees
        '';
      };
    in
    {
      packages.x86_64-linux.default = host;
      devShells.x86_64-linux.default = pkgs.mkShellNoCC {
        packages = with pkgs; [
          host
          gh
          git
          just
          jq
          openssl
          ripgrep
          fd
          nixfmt
        ];
      };
    };
}
