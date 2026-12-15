# Registers a freshly deployed thumbnail DLL for the current user and removes
# DLLs from earlier deploys that are no longer loaded.
param([Parameter(Mandatory)] [string] $Dll)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$path = Join-Path $PSScriptRoot $Dll
$p = Start-Process regsvr32.exe -ArgumentList '/s', "`"$path`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "regsvr32 basarisiz: $($p.ExitCode)" }
Write-Host "Kayitli simge eklentisi: $path"

Get-ChildItem 'hoylu_thumbnailer-*.dll' | Where-Object Name -ne $Dll | ForEach-Object {
    Remove-Item $_ -ErrorAction SilentlyContinue
}
