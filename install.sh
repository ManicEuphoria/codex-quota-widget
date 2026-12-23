#!/bin/sh
# macOS 安装 / 升级：curl -fsSL https://raw.githubusercontent.com/ManicEuphoria/ny-quota-widget/main/install.sh | sh
set -e
url=https://github.com/ManicEuphoria/ny-quota-widget/releases/latest/download/ny-quota-widget-macos.tar.gz
app="/Applications/号池额度.app"
tmp=$(mktemp -d)
echo "下载 $url"
curl -fsSL "$url" | tar -xz -C "$tmp"
pkill -f "号池额度.app/Contents/MacOS/" 2>/dev/null || true
rm -rf "$app"
mv "$tmp/号池额度.app" "$app"
xattr -dr com.apple.quarantine "$app" 2>/dev/null || true
open "$app"
echo "已安装到 $app 并启动。右键浮窗可设置开机启动。"
