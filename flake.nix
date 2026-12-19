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
          # The versions Flutter's Gradle plugin asks for (FlutterExtension: compileSdk and targetSdk 36, its NDK),
          # platform 35 for plugins that compile against it (`jni`, under path_provider_android), platform 37 for
          # flutter_local_notifications (apps/mobile compiles against it), and the build tools
          # the Android Gradle plugin in apps/mobile/android uses. An image for the emulators on Linux.
          android = pkgs.androidenv.composeAndroidPackages {
            platformVersions = [
              "35"
              "36"
              "37"
            ];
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

            # Flutter points Gradle at the Android projects of the SDK's own plugins (integration_test), and Gradle 9
            # refuses to configure a project in a directory it can't write to, such as the read-only nix store. So the
            # shell runs Flutter from a writable copy of the SDK under the user's cache: `packages/` is a tree of real,
            # writable directories whose files link back to the store, and every other entry links to the store. The
            # copy is keyed by the SDK's store path, made once, and swapped in atomically, so concurrent shells and a
            # Flutter update each get a complete copy. The `flutter` script reads FLUTTER_ROOT.
            shellHook = ''
              _pulse_flutter_sdk=${pkgs.flutter}
              _pulse_flutter_root="''${XDG_CACHE_HOME:-$HOME/.cache}/pulse/flutter-sdk/$(basename "$_pulse_flutter_sdk")"
              if [ ! -d "$_pulse_flutter_root" ]; then
                mkdir -p "$(dirname "$_pulse_flutter_root")"
                _pulse_tmp=$(mktemp -d "$_pulse_flutter_root.tmp.XXXXXX")
                for _pulse_entry in "$_pulse_flutter_sdk"/* "$_pulse_flutter_sdk"/.[!.]*; do
                  [ -e "$_pulse_entry" ] || [ -L "$_pulse_entry" ] || continue
                  [ "$(basename "$_pulse_entry")" = packages ] && continue
                  ln -s "$_pulse_entry" "$_pulse_tmp/"
                done
                cp -rLs "$_pulse_flutter_sdk/packages" "$_pulse_tmp/packages"
                find "$_pulse_tmp/packages" -type d -exec chmod u+w {} +
                if ! mv -T "$_pulse_tmp" "$_pulse_flutter_root" 2>/dev/null; then
                  # Another shell made it first.
                  rm -rf "$_pulse_tmp"
                fi
              fi
              export FLUTTER_ROOT="$_pulse_flutter_root"
              unset _pulse_flutter_sdk _pulse_flutter_root _pulse_tmp _pulse_entry
              echo "Pulse dev shell: cargo (apps/backend), flutter (apps/mobile), uv (apps/planner, scripts/). See AGENTS.md."
            '';
          };
        }
      );
    };
}
