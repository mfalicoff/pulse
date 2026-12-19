{
  description = "Pulse development shell: Rust for apps/backend, Flutter and the Android SDK for apps/mobile, Python and uv for apps/planner and scripts/";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              # The Android SDK is unfree, and its licence has to be accepted to build it.
              config = {
                allowUnfree = true;
                android_sdk.accept_license = true;
              };
            }
          )
        );
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          lib = pkgs.lib;
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          python = pkgs.python312;
          jdk = pkgs.jdk17;
          # The versions Flutter's Gradle plugin asks for (FlutterExtension: compileSdk and targetSdk 36, its NDK), and
          # the build tools the Android Gradle plugin in apps/mobile/android uses. An image for the emulators on Linux.
          android = pkgs.androidenv.composeAndroidPackages {
            platformVersions = [ "36" ];
            buildToolsVersions = [
              "35.0.0"
              "36.0.0"
            ];
            includeNDK = true;
            ndkVersions = [ "28.2.13676358" ];
            cmakeVersions = [ "3.22.1" ];
            includeEmulator = isLinux;
            includeSystemImages = isLinux;
            systemImageTypes = [ "google_apis" ];
            abiVersions = if pkgs.stdenv.hostPlatform.isAarch64 then [ "arm64-v8a" ] else [ "x86_64" ];
          };
          androidSdk = "${android.androidsdk}/libexec/android-sdk";
          # Prebuilt wheels from PyPI (OR-Tools) link against these.
          wheelLibs = [
            pkgs.stdenv.cc.cc.lib
            pkgs.zlib
          ];
        in
        {
          default = pkgs.mkShell {
            packages = [
              # apps/backend
              pkgs.cargo
              pkgs.rustc
              pkgs.clippy
              pkgs.rustfmt
              pkgs.sqlite
              # apps/mobile
              pkgs.flutter
              jdk
              android.androidsdk
              # apps/planner and scripts/
              python
              pkgs.uv
              # Everywhere
              pkgs.git
              pkgs.gh
            ];

            env = {
              # uv uses this Python instead of downloading its own, which wouldn't run on NixOS.
              UV_PYTHON = "${python}/bin/python3";
              UV_PYTHON_DOWNLOADS = "never";
              JAVA_HOME = jdk.home;
              ANDROID_HOME = androidSdk;
              ANDROID_SDK_ROOT = androidSdk;
              ANDROID_NDK_ROOT = "${androidSdk}/ndk-bundle";
            }
            // lib.optionalAttrs isLinux {
              LD_LIBRARY_PATH = lib.makeLibraryPath wheelLibs;
              # Gradle's own aapt2 is a generic Linux binary that doesn't run on NixOS; use the SDK's.
              GRADLE_OPTS = "-Dorg.gradle.project.android.aapt2FromMavenOverride=${androidSdk}/build-tools/36.0.0/aapt2";
            };

            shellHook = ''
              echo "Pulse dev shell: cargo (apps/backend), flutter (apps/mobile), uv (apps/planner, scripts/). See AGENTS.md."
            '';
          };
        }
      );
    };
}
