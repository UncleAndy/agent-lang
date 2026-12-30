{
  description = "AgentLang tools";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
  outputs = { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      cli = pkgs.rustPlatform.buildRustPackage {
        pname = "agentlang";
        version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;
        src = ./.;
        cargoLock.lockFile = ./Cargo.lock;
        doCheck = true;
        meta.mainProgram = "al";
      };
      grammarParity = pkgs.runCommand "agentlang-grammar-parity" {
        nativeBuildInputs = [ (pkgs.python3.withPackages (p: [ p.lark ])) ];
      } ''
        python3 ${./scripts/check-grammar-parity.py} --al ${cli}/bin/al --repo ${./.}
        touch $out
      '';
    in {
      packages.${system}.default = cli;
      checks.${system} = {
        default = cli;
        grammar-parity = grammarParity;
      };
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy (python3.withPackages (p: [ p.lark ])) ];
        shellHook = ''
          export CARGO_TARGET_DIR="$HOME/.cache/agentlang-target"
        '';
      };
    };
}
