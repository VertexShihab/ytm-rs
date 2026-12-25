#!/usr/bin/env bash
# Checks that a release has every file under both of its names: the app's (aeri-...),
# and the one from before it was renamed (ytm-rs-...), which is all that copies from
# then look for when they update. Each platform job uploads both names straight to the
# draft release; this runs before publishing and fails if any file is missing or empty,
# naming each. The AppImage, .rpm and Arch package may be missing (the release goes
# ahead without one whose build failed), but not empty.
#
#   gh release view <tag> --json assets --jq '.assets[] | "\(.name) \(.size)"' |
#     bash .github/scripts/release-files.sh <version>
#
# src/update.rs asks for the same names (a test there lists the old ones).
set -euo pipefail

version=${1:?usage: release-files.sh <version>}
deb=${version/-nightly./+nightly.}
dotted=${version//-/.}
required=(
  "-setup-$version.exe" "-setup-$version-arm64.exe"
  "-portable-$version.zip" "-portable-$version-arm64.zip"
  "-setup-$version-macos-aarch64.dmg" "-setup-$version-macos-x86_64.dmg"
  "-portable-$version-macos-aarch64.zip" "-portable-$version-macos-x86_64.zip"
  "-$version-linux-x86_64.tar.gz" "-portable-$version-linux-x86_64.tar.gz"
  "_${deb}_amd64.deb"
)
optional=(
  "-$version-linux-x86_64.AppImage"
  "-$dotted-1.x86_64.rpm" "-$dotted-1-x86_64.pkg.tar.zst"
)
declare -A sizes=()
while read -r name size; do
  [ -n "$name" ] && sizes["$name"]=$size
done
failed=0
for file in "${required[@]}" "${optional[@]}"; do
  for prefix in aeri ytm-rs; do
    name="$prefix$file"
    if [ "${sizes[$name]:-0}" -gt 0 ] 2>/dev/null; then
      :
    elif [ -n "${sizes[$name]:-}" ]; then
      echo "::error::empty: $name" >&2
      failed=1
    elif [[ " ${optional[*]} " == *" $file "* ]]; then
      echo "::warning::missing, going ahead without it: $name"
    else
      echo "::error::missing: $name" >&2
      failed=1
    fi
  done
done
exit $failed
