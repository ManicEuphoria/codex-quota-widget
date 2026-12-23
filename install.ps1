# Windows 安装 / 升级：irm https://raw.githubusercontent.com/ManicEuphoria/ny-quota-widget/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # PowerShell 5 显示进度条时下载会慢很多
$url = 'https://github.com/ManicEuphoria/ny-quota-widget/releases/latest/download/ny-quota-widget-windows-x64.exe'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\ny-quota-widget'
$exe = Join-Path $dir 'ny-quota-widget.exe'
New-Item -ItemType Directory -Force $dir | Out-Null
Get-Process ny-quota-widget -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
Write-Host "下载 $url"
Invoke-WebRequest -UseBasicParsing $url -OutFile $exe
Start-Process $exe
Write-Host "已安装到 $exe 并启动。右键浮窗可设置开机启动。"
