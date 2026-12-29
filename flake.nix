{
  description = "Shulni explicit-effect systems programming language";
  # This revision pins the stable Rust toolchain (1.99.1) without a Rust overlay.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/c0e0185d28c3e3e945c9a937dc59cc1f7ea5c684";
  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      pkgsFor = system: import nixpkgs { inherit system; };
    in {
      packages = forAllSystems (system:
        let
          pkgs = pkgsFor system;
          shulni = pkgs.rustPlatform.buildRustPackage {
            pname = "shulni";
            version = pkgs.lib.removeSuffix "\n" (builtins.readFile ./VERSION);
            src = self;
            cargoLock.lockFile = ./Cargo.lock;
            # Match the release bundle: sn-lsp uses the separate srx-sn worker.
            cargoBuildNoDefaultFeatures = true;
            cargoBuildFeatures = [ "srx-sn/dwarf" ];
            cargoBuildFlags = [
              "--locked" "--bins"
              "-p" "srx-sn" "-p" "sn-lsp" "-p" "sn-bridge" "-p" "sn-reg"
            ];
            # The Rust CI jobs run the workspace test suite.
            doCheck = false;
            postInstall = ''
              mkdir -p "$out/share/shulni" "$out/share/licenses/shulni"
              cp -R stdlib "$out/share/shulni/"
              cp LICENSE NOTICE "$out/share/licenses/shulni/"
            '';
            doInstallCheck = true;
            installCheckPhase = ''
              runHook preInstallCheck
              for bin in srx-sn sn-lsp sn-bridge sn-reg; do
                test -x "$out/bin/$bin"
              done
              "$out/bin/srx-sn" --help
              runHook postInstallCheck
            '';
            meta = {
              license = pkgs.lib.licenses.asl20;
              mainProgram = "srx-sn";
            };
          };
        in {
          inherit shulni;
          default = shulni;
        });
      checks = forAllSystems (system: {
        release = self.packages.${system}.default;
      });
      devShells = forAllSystems (system:
        let pkgs = pkgsFor system;
        in {
          default = pkgs.mkShell {
            packages = [ pkgs.rustc pkgs.cargo pkgs.pkg-config ];
          };
        });
    };
}
