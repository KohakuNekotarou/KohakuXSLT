# Builds KohakuXSLT.lib, kxtest.exe and kxrun.exe (Release x64 unless -Configuration says otherwise)
# and runs the unit tests. Exit code 1 when a build or a test failed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File build/build.ps1 [-Configuration Debug] [-Filter <substring>] [-NoTest]
# MSBuild runs without -m: one project at a time (parallel builds have left zero-byte .obj files on this machine).
#
# The compiler is MSVC 14.42 (the v143 toolset of Visual Studio 2022 17.12): the library is linked into plug-ins
# built with the InDesign SDK, whose precompiled headers accept no other MSVC. The newest Visual Studio that holds
# a 14.42 toolset is used, and the toolset is named to MSBuild, so a newer one installed beside it is not picked up.
param(
    [string]$Configuration = "Release",
    [string]$Filter = "",
    [switch]$NoTest
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

# The MSBuild.exe of the newest Visual Studio holding an MSVC 14.42 toolset, and that toolset's version.
function Find-Toolset {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path -LiteralPath $vswhere)) {
        throw "build.ps1: vswhere.exe is not there ($vswhere) - no Visual Studio is installed"
    }
    # Out-String first: Windows PowerShell's ConvertFrom-Json hands a JSON array on as one object.
    $installs = @(& $vswhere -all -products * -prerelease -format json | Out-String | ConvertFrom-Json)
    $seen = @()
    foreach ($vs in @($installs | ForEach-Object { $_ } | Sort-Object { [version]$_.installationVersion } -Descending)) {
        $msb = Join-Path $vs.installationPath "MSBuild\Current\Bin\MSBuild.exe"
        $tools = Join-Path $vs.installationPath "VC\Tools\MSVC"
        $have = @()
        if (Test-Path -LiteralPath $tools) { $have = @(Get-ChildItem -LiteralPath $tools -Directory | Select-Object -ExpandProperty Name) }
        $seen += "  " + $vs.displayName + " " + $vs.installationVersion + ": " + $(if ($have.Count) { $have -join ", " } else { "no MSVC" })
        $pick = $have | Where-Object { $_ -like "14.42.*" } | Sort-Object { [version]$_ } -Descending | Select-Object -First 1
        if ($pick -and (Test-Path -LiteralPath $msb) -and (Test-Path -LiteralPath (Join-Path $tools "$pick\bin\Hostx64\x64\cl.exe"))) {
            return @($msb, $pick)
        }
    }
    throw ("build.ps1: no Visual Studio holds MSVC 14.42. In the Visual Studio Installer add the individual component " +
           "'MSVC v143 - VS 2022 C++ x64/x86 build tools (v14.42-17.12)'. What each one holds:`n" + ($seen -join "`n"))
}

$msbuild, $vctools = Find-Toolset
foreach ($project in @("KohakuXSLT", "kxtest", "kxrun")) {
    & $msbuild (Join-Path $here "$project.vcxproj") /p:Configuration=$Configuration /p:Platform=x64 "/p:VCToolsVersion=$vctools" /t:Build /nologo /v:minimal /clp:NoSummary
    if ($LASTEXITCODE -ne 0) {
        Write-Host "BUILD FAILED: $project"
        exit 1
    }
}
if ($NoTest) { exit 0 }

$kxtest = Join-Path $here "x64\$Configuration\kxtest.exe"
if ($Filter -ne "") { & $kxtest --filter $Filter } else { & $kxtest }
exit $LASTEXITCODE
