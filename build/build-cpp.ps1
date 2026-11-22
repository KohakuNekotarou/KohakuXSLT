# The C++ processor (kept until the Rust one replaces it; the tag cpp-m1c-t4 keeps it afterwards): builds
# KohakuXSLT.lib, kxtest.exe and kxrun.exe (Release x64 unless -Configuration says otherwise) and runs the unit tests.
# Exit code 1 when a build or a test failed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File build/build-cpp.ps1 [-Configuration Debug] [-Filter <substring>] [-NoTest]
# MSBuild runs without -m: one project at a time (parallel builds have left zero-byte .obj files on this machine).
param(
    [string]$Configuration = "Release",
    [string]$Filter = "",
    [switch]$NoTest
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
. (Join-Path $here "toolset.ps1")

$toolset = Find-Toolset
foreach ($project in @("KohakuXSLT", "kxtest", "kxrun")) {
    & $toolset.MSBuild (Join-Path $here "$project.vcxproj") /p:Configuration=$Configuration /p:Platform=x64 "/p:VCToolsVersion=$($toolset.VCTools)" /t:Build /nologo /v:minimal /clp:NoSummary
    if ($LASTEXITCODE -ne 0) {
        Write-Host "BUILD FAILED: $project"
        exit 1
    }
}
if ($NoTest) { exit 0 }

$kxtest = Join-Path $here "x64\$Configuration\kxtest.exe"
if ($Filter -ne "") { & $kxtest --filter $Filter } else { & $kxtest }
exit $LASTEXITCODE
