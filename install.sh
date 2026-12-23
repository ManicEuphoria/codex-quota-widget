#!/bin/sh
# macOS 安装 / 升级：curl -fsSL https://<中转域名>/v1/ny/widget/install.sh | sh
# 下载地址的域名占位符由中转在下发时替换
set -e
url=__BASE_URL__/v1/ny/widget/ny-quota-widget-macos.tar.gz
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
