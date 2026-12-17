#!/bin/sh
# Writes the launchd plist of the Mac's power helper into the app bundle (ADR 0193): the file
# SMAppService.daemon(plistName:) registers. The label is the profile's (SOYEHT_POWERD_LABEL, set
# by the project and by scripts/package_mac.py from contracts/profiles.json); the engine's
# signing identifier it admits is the same prefix with ".engine". The program is the one
# scripts/package_mac.py puts in Contents/MacOS.
set -eu
label="$SOYEHT_POWERD_LABEL"
engine="${label%.powerd}.engine"
test "$engine" != "$label.engine"
directory="$TARGET_BUILD_DIR/$CONTENTS_FOLDER_PATH/Library/LaunchDaemons"
mkdir -p "$directory"
cat > "$directory/$label.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>$label</string>
	<key>BundleProgram</key>
	<string>Contents/MacOS/soyeht-powerd</string>
	<key>ProgramArguments</key>
	<array>
		<string>soyeht-powerd</string>
		<string>--label</string>
		<string>$label</string>
		<string>--engine-identifier</string>
		<string>$engine</string>
	</array>
	<key>AssociatedBundleIdentifiers</key>
	<array>
		<string>$PRODUCT_BUNDLE_IDENTIFIER</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
	<key>StandardErrorPath</key>
	<string>/var/log/$label.log</string>
</dict>
</plist>
PLIST
