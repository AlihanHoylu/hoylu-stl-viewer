# Clears Explorer's thumbnail cache so new thumbnails are generated.
# Run from the desktop session (e.g. over Remote Desktop), not over SSH:
# it restarts Explorer for the signed-in user.
$ErrorActionPreference = 'Stop'
Stop-Process -Name explorer -Force
Start-Sleep -Seconds 1
Remove-Item "$env:LOCALAPPDATA\Microsoft\Windows\Explorer\thumbcache_*.db" -Force -ErrorAction SilentlyContinue
Start-Process explorer.exe
