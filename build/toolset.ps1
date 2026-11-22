# Which Visual Studio and which MSVC toolset build what the InDesign SDK plug-ins link: MSVC 14.42 (the v143 toolset of
# Visual Studio 2022 17.12), whose precompiled headers the SDK accepts. Dot-source this file, then call Find-Toolset:
# it returns @{ Root = <the Visual Studio folder>; MSBuild = <its MSBuild.exe>; VCTools = <the 14.42.x version> } from
# the newest Visual Studio holding a 14.42 toolset, and throws (listing what each one holds) when none does.
function Find-Toolset {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path -LiteralPath $vswhere)) {
        throw "toolset.ps1: vswhere.exe is not there ($vswhere) - no Visual Studio is installed"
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
            return @{ Root = $vs.installationPath; MSBuild = $msb; VCTools = $pick }
        }
    }
    throw ("toolset.ps1: no Visual Studio holds MSVC 14.42. In the Visual Studio Installer add the individual component " +
           "'MSVC v143 - VS 2022 C++ x64/x86 build tools (v14.42-17.12)'. What each one holds:`n" + ($seen -join "`n"))
}
