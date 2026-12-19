#!/usr/bin/env bash
# Applies the patches in tool/flutter_patches/ to the Flutter SDK at $FLUTTER_ROOT (or the one `flutter` on the PATH
# runs), so the next `flutter` command rebuilds the Flutter tool with them. CI runs it before the iOS simulator
# integration tests; on the Mac, run it once per Flutter SDK if `flutter test integration_test -d <simulator>` stops
# at "Waiting for VM Service port to be available...".
#
# Safe to run again: a patch that is already applied is skipped. A patch that applies neither way fails the run, so
# a Flutter upgrade can't silently drop it: remove the patch once the pinned Flutter contains the fix.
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

rebuild=false
for patch_file in "$patches_dir"/*.patch; do
  name="$(basename "$patch_file")"
  if patch -p1 -d "$FLUTTER_ROOT" --reverse --dry-run --force --silent < "$patch_file" > /dev/null 2>&1; then
    echo "$name: already applied"
  elif patch -p1 -d "$FLUTTER_ROOT" --forward --dry-run --force --silent < "$patch_file" > /dev/null 2>&1; then
    patch -p1 -d "$FLUTTER_ROOT" --forward --force --silent < "$patch_file"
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
