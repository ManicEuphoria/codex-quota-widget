$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path C:\ny-quota\logs | Out-Null
Copy-Item C:\Windows\Temp\ny-quota.exe C:\ny-quota\ny-quota.exe -Force
Copy-Item C:\Windows\Temp\ny-quota-service.xml C:\ny-quota\ny-quota-service.xml -Force
if (-not (Test-Path C:\ny-quota\ny-quota-service.exe)) { Copy-Item C:\sub2api\sub2api-service.exe C:\ny-quota\ny-quota-service.exe }
if (-not (Get-Service ny-quota -ErrorAction SilentlyContinue)) { & C:\ny-quota\ny-quota-service.exe install }
& C:\ny-quota\ny-quota-service.exe restart
Start-Sleep -Seconds 2
Get-Service ny-quota | Select-Object Name, Status
Get-NetTCPConnection -State Listen -LocalPort 8091 | Select-Object LocalAddress, LocalPort
