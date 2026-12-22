{
  description = "Timeline desktop app development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            pkg-config
            rustup
            git
            nodejs
            perf
            flamegraph
            wasm-bindgen-cli_0_2_126
          ];

          shellHook = ''
            rustup target add wasm32-unknown-unknown >/dev/null 2>&1 || true
          '';

          buildInputs = with pkgs; [
            wayland
            wayland-protocols
            libxkbcommon
            libx11
            libxcursor
            libxrandr
            libxi
            libGL
            vulkan-loader
            openssl
          ];

          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            wayland
            libxkbcommon
            libx11
            libxcursor
            libxrandr
            libxi
            libGL
            vulkan-loader
          ]);
        };
      });
    };
}
