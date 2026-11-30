<#
.SYNOPSIS
  Signs the Silk Save Windows executable and NSIS installer using Windows signtool.exe.
.EXAMPLE
  .\sign-installer.ps1 -CertPath "C:\certs\silksave.pfx" -CertPassword "secret"
#>
param(
  [Parameter(Mandatory = $true)]
  [string]$CertPath,
  [Parameter(Mandatory = $true)]
  [string]$CertPassword,
  [string]$TimestampUrl = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"
$TargetExe = Join-Path $PSScriptRoot "..\target\release\snapsave-desktop.exe"
$SetupExe = Get-ChildItem (Join-Path $PSScriptRoot "..\target\release\bundle\nsis\*-setup.exe") | Select-Object -First 1

foreach ($file in @($TargetExe, $SetupExe.FullName)) {
  if ($file -and (Test-Path $file)) {
    Write-Host "Signing $file ..."
    & signtool.exe sign /f $CertPath /p $CertPassword /fd SHA256 /tr $TimestampUrl /td SHA256 $file
    if ($LASTEXITCODE -ne 0) {
      throw "signtool failed on $file"
    }
  }
}
Write-Host "Code signing complete."
