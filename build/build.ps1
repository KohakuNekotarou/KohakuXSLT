# Builds KohakuXSLT.lib, kxtest.exe and kxrun.exe (Release x64 unless -Configuration says otherwise)
# and runs the unit tests. Exit code 1 when a build or a test failed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File build/build.ps1 [-Configuration Debug] [-Filter <substring>] [-NoTest]
# MSBuild runs without -m: one project at a time (parallel builds have left zero-byte .obj files on this machine).
param(
    [string]$Configuration = "Release",
    [string]$Filter = "",
    [switch]$NoTest
)
$ErrorActionPreference = "Stop"
$msbuild = "C:\Program Files\Microsoft Visual Studio\2022v17-12-6\Community\MSBuild\Current\Bin\MSBuild.exe"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

foreach ($project in @("KohakuXSLT", "kxtest", "kxrun")) {
    & $msbuild (Join-Path $here "$project.vcxproj") /p:Configuration=$Configuration /p:Platform=x64 /t:Build /nologo /v:minimal /clp:NoSummary
    if ($LASTEXITCODE -ne 0) {
        Write-Host "BUILD FAILED: $project"
        exit 1
    }
}
if ($NoTest) { exit 0 }

$kxtest = Join-Path $here "x64\$Configuration\kxtest.exe"
if ($Filter -ne "") { & $kxtest --filter $Filter } else { & $kxtest }
exit $LASTEXITCODE
