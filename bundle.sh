#!/usr/bin/env bash
set -euo pipefail

APP_NAME="HP Scan"
APP_DIR="${HOME}/Applications/${APP_NAME}.app"

echo "Building release binary..."
cargo build --release

echo "Packaging ${APP_DIR}..."
mkdir -p "${APP_DIR}/Contents/MacOS"
cp target/release/hp-scan "${APP_DIR}/Contents/MacOS/hp-scan"
chmod +x "${APP_DIR}/Contents/MacOS/hp-scan"

cat > "${APP_DIR}/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>HP Scan</string>
    <key>CFBundleDisplayName</key>
    <string>HP Scan</string>
    <key>CFBundleIdentifier</key>
    <string>com.local.hp-scan</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleExecutable</key>
    <string>hp-scan</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>HP Scan communicates with your AirScan/eSCL scanner on the local Wi-Fi network.</string>
    <key>NSBonjourServices</key>
    <array>
        <string>_uscan._tcp</string>
        <string>_uscans._tcp</string>
    </array>
</dict>
</plist>
EOF

codesign --force --deep --sign - "${APP_DIR}"
echo "Done! Installed to ${APP_DIR}"
