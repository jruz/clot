{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs =
    { nixpkgs, ... }:
    let
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      sandbox = pkgs.writeShellApplication {
        name = "sandbox";
        runtimeInputs = with pkgs; [
          docker-client
          git
          coreutils
          nushell
        ];
        text = ''
          exec nu ${./scripts/sandbox.nu} "$@"
        '';
      };
    in
    {
      devShells.x86_64-linux.default = pkgs.mkShellNoCC {
        packages = with pkgs; [
          sandbox
          gh
          git
          just
          nushell
          ripgrep
          fd
          nixfmt
        ];
      };
    };
}
