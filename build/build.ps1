# Builds Kohaku XSLT (Rust, release) and runs its unit tests, then builds and runs source/kx-capi/cpp/capi_test.cpp,
# which calls the C entry points the way an InDesign plug-in does (MSVC 14.42, /MD /EHsc /vmg /std:c++17).
# Exit code 1 when a build or a test failed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File build/build.ps1 [-Filter <substring>] [-NoTest] [-TestTarget <folder>]
# -TestTarget builds the unit tests' executables in another folder (the library stays in target\release): for a
# machine whose antivirus holds new executables under target\ but lets them run in a folder it excludes.
# The C++ processor this replaced is kept under the git tag cpp-m1c-t4.
param(
    [string]$Filter = "",
    [switch]$NoTest,
    [string]$TestTarget = ""
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $here
. (Join-Path $here "toolset.ps1")
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path -LiteralPath $cargo)) { throw "build.ps1: cargo is not there ($cargo) - install Rust with rustup" }

Push-Location $root
try {
    & $cargo build --release --workspace --quiet
    if ($LASTEXITCODE -ne 0) { Write-Host "BUILD FAILED: cargo build"; exit 1 }
    if ($NoTest) { exit 0 }
    $targetArgs = @()
    if ($TestTarget -ne "") { $targetArgs = @("--target-dir", $TestTarget) }
    if ($Filter -ne "") { & $cargo test --release --workspace --quiet @targetArgs -- $Filter } else { & $cargo test --release --workspace --quiet @targetArgs }
    if ($LASTEXITCODE -ne 0) { Write-Host "TESTS FAILED: cargo test"; exit 1 }

    # The C entry points from C++, built as the plug-ins are built.
    $toolset = Find-Toolset
    $out = Join-Path $root "target\capi"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    $vcvars = Join-Path $toolset.Root "VC\Auxiliary\Build\vcvars64.bat"
    $source = Join-Path $root "source\kx-capi\cpp\capi_test.cpp"
    $include = Join-Path $root "source\include"
    $lib = Join-Path $root "target\release\kohaku_xslt.lib"
    $exe = Join-Path $out "capi_test.exe"
    $system = "kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib"
    # vcvars64.bat looks for vswhere.exe on the PATH.
    $installer = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer"
    $line = "set `"PATH=$installer;%PATH%`" && call `"$vcvars`" -vcvars_ver=$($toolset.VCTools) >nul && cl /nologo /EHsc /MD /std:c++17 /vmg /W4 /WX /O2 " +
            "/I`"$include`" /Fo`"$out\\`" /Fe`"$exe`" `"$source`" `"$lib`" $system /link /nologo"
    cmd /c $line
    if ($LASTEXITCODE -ne 0) { Write-Host "BUILD FAILED: capi_test.cpp"; exit 1 }
    & $exe
    if ($LASTEXITCODE -ne 0) { Write-Host "TESTS FAILED: capi_test"; exit 1 }
}
finally {
    Pop-Location
}
exit 0
