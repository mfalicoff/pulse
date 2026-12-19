#!/usr/bin/env bash
# Applies the patches in tool/flutter_patches/ to the Flutter SDK at $FLUTTER_ROOT (or the one `flutter` on the PATH
# runs), so the next `flutter` command rebuilds the Flutter tool with them. CI runs it before the iOS simulator
# integration tests; on the Mac, run it once per Flutter SDK if `flutter test integration_test -d <simulator>` stops
# at "Waiting for VM Service port to be available...".
#
# Safe to run again: a patch this script already applied is skipped. A patch that doesn't apply, or that the SDK
# already contains without this script having applied it, fails the run, so a Flutter upgrade can't leave it behind
# silently: remove the patch once the pinned Flutter contains the fix.
set -euo pipefail

patches_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/flutter_patches"

if [ -z "${FLUTTER_ROOT:-}" ]; then
  flutter_bin="$(command -v flutter)"
  FLUTTER_ROOT="$(cd "$(dirname "$(readlink -f "$flutter_bin")")/.." && pwd)"
fi
if [ ! -d "$FLUTTER_ROOT/packages/flutter_tools" ]; then
  echo "No Flutter SDK at $FLUTTER_ROOT" >&2
  exit 1
fi

# Records which patches this script applied, so a patch found already in the SDK is told apart from a Flutter
# release that ships the fix itself.
applied_dir="$FLUTTER_ROOT/bin/cache/pulse_patches"

rebuild=false
for patch_file in "$patches_dir"/*.patch; do
  name="$(basename "$patch_file")"
  if patch -p1 -d "$FLUTTER_ROOT" --reverse --dry-run --force --silent < "$patch_file" > /dev/null 2>&1; then
    if [ ! -f "$applied_dir/$name" ]; then
      echo "This Flutter SDK already contains $name: remove the patch (see its header)." >&2
      exit 1
    fi
    echo "$name: already applied"
  elif patch -p1 -d "$FLUTTER_ROOT" --forward --dry-run --force --silent < "$patch_file" > /dev/null 2>&1; then
    patch -p1 -d "$FLUTTER_ROOT" --forward --force --silent < "$patch_file"
    mkdir -p "$applied_dir"
    touch "$applied_dir/$name"
    echo "$name: applied"
    rebuild=true
  else
    echo "$name doesn't apply to the Flutter SDK at $FLUTTER_ROOT. If this Flutter version already contains the fix," \
      "remove the patch (see its header)." >&2
    exit 1
  fi
done

if [ "$rebuild" = true ]; then
  # The tool's snapshot is rebuilt when its stamp is missing (bin/internal/shared.sh).
  rm -f "$FLUTTER_ROOT/bin/cache/flutter_tools.stamp"
  echo "The Flutter tool is rebuilt on the next flutter command."
fi
