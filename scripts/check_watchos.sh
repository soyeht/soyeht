#!/bin/bash
# Builds the four targets of apps/shared that a watch app links, `SoyehtAvatar`, `SoyehtVoice`,
# `SoyehtWatchRelay` and `SoyehtTheme`,
# for the watchOS SDK, once for each slice a watch runs: `arm64` (Series 9 and later, the Ultra 2
# and later and the SE 3) and `arm64_32` (Series 6 to 8, the second-generation SE and the first
# Ultra, where `Int` has 32 bits). The deployment target is the `.watchOS(...)` of
# apps/shared/Package.swift: the triple carries none, so the manifest is the only place it is
# written.
#
# The target (watchOS 11) covers the watches that run watchOS 26 and, as announced, watchOS 27 (it
# drops Series 6 to 8, the SE 2 and the first Ultra, and adds Series 12 and the Ultra 4). The 26.5 SDK
# lists no Series 12 or Ultra 4 (`arm64e` in the 27 beta's device table): that slice is unproven
# here and is checked on a real watch in the watch app's slice (W3).
#
# It uses `swift build --target` with `--sdk` and a triple. `xcodebuild -destination
# generic/platform=watchOS` is not used: it refuses the destination unless the watchOS platform
# component is installed through Xcode, which a SDK on disk does not make true, and `swift build
# --product` would build SwiftTerm, which has no watchOS support and is not a dependency of these
# four targets. A host without the watchOS SDK fails here: a step that skipped would hide a break.
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
sdk="$(xcrun --sdk watchos --show-sdk-path 2>/dev/null)" || {
    echo "check_watchos: the watchOS SDK is not installed (Xcode > Settings > Components)" >&2
    exit 1
}
for arch in arm64 arm64_32; do
    for target in SoyehtAvatar SoyehtVoice SoyehtWatchRelay SoyehtTheme; do
        echo "== $target for watchOS $arch"
        swift build --package-path "$repo_root/apps/shared" --target "$target" \
            --scratch-path "$repo_root/.cache/swift-watchos/$arch" \
            --sdk "$sdk" --triple "$arch-apple-watchos"
    done
done

# The watch app itself (`SoyehtWatch` of the iPhone project) for the same two device slices and for the
# watch simulator, unsigned. A target build with `-sdk` is used for the reason above: a destination
# needs a platform component that a SDK on disk does not make true. The build must leave a binary of
# the slice it was asked for: a project whose target holds no phase builds nothing and still succeeds.
# The asset catalog, with the app's icon, is compiled in these builds: the watch's asset compiler wants a
# simulator runtime of the SDK's own version (Xcode > Settings > Components, or
# `xcodebuild -downloadPlatform watchOS`), which the check below proves by finding the icon in the app.
packages="$repo_root/.cache/apple-packages"
for slice in "watchos arm64" "watchos arm64_32" "watchsimulator arm64"; do
    read -r sdk_name arch <<<"$slice"
    echo "== SoyehtWatch for $sdk_name $arch"
    work="$repo_root/.cache/watch-app/$sdk_name-$arch"
    xcodebuild -project "$repo_root/apps/ios/SoyehtPhone.xcodeproj" -target SoyehtWatch -sdk "$sdk_name" \
        -configuration Release -skipPackagePluginValidation -clonedSourcePackagesDirPath "$packages" \
        SYMROOT="$work/Products" OBJROOT="$work/Intermediates" ARCHS="$arch" ONLY_ACTIVE_ARCH=NO \
        CODE_SIGNING_ALLOWED=NO build
    app="$(find "$work/Products" -maxdepth 2 -name '*.app' -type d | head -1)"
    binary="$app/$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Info.plist")"
    [[ -f "$app/Assets.car" ]] || { echo "check_watchos: the watch app has no compiled asset catalog (its icon) for $slice" >&2; exit 1; }
    [[ -f "$binary" ]] || { echo "check_watchos: the watch app has no binary for $slice" >&2; exit 1; }
    [[ "$(lipo -archs "$binary")" == "$arch" ]] || {
        echo "check_watchos: the watch app is not built for $arch (it is $(lipo -archs "$binary"))" >&2
        exit 1
    }
done
