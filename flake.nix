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
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = [ pkgs.gtk3 pkgs.webkitgtk_4_1 ];
        doCheck = true;
        meta.mainProgram = "al";
      };
      grammarParity = pkgs.runCommand "agentlang-grammar-parity" {
        nativeBuildInputs = [ (pkgs.python3.withPackages (p: [ p.lark ])) ];
      } ''
        python3 ${./scripts/check-grammar-parity.py} --al ${cli}/bin/al --repo ${./.}
        touch $out
      '';
      viewerE2e = pkgs.runCommand "agentlang-viewer-e2e" {
        nativeBuildInputs = [
          (pkgs.python3.withPackages (p: [ p.selenium ]))
          pkgs.firefox
          pkgs.geckodriver
        ];
      } ''
        export HOME="$TMPDIR/home"
        export MOZ_HEADLESS=1
        mkdir -p "$HOME"
        python3 ${./tests/e2e/viewer.py} ${cli}/bin/al ${./examples/split-alerts}
        touch $out
      '';
    in {
      packages.${system}.default = cli;
      checks.${system} = {
        default = cli;
        grammar-parity = grammarParity;
        viewer-e2e = viewerE2e;
      };
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy pkg-config gtk3 webkitgtk_4_1 (python3.withPackages (p: [ p.lark ])) ];
        shellHook = ''
          export CARGO_TARGET_DIR="$HOME/.cache/agentlang-target"
        '';
      };
    };
}
