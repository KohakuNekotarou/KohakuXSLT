# Runs each hostile stylesheet of cases.tsv through kxrun under its limits, watching the process from outside:
# a case passes when kxrun ends by itself within its seconds (and 5 more) with one of the expected error codes, its
# peak working set never past three times its megabytes and 100 more. A process past either is killed, and the case
# fails (a streamed case's own peak column, when it has one, takes the place of that bound). The peak is the process's own (GetProcessMemoryInfo on its handle once it has ended), so a case that ends
# between two looks of the watch is measured too; the watch, every 100 ms, is only what kills a process that runs on.
# One line a case goes to the console and to <OutDir>\summary.txt:  name|verdict|seconds|peak MB|peak / limit
# Exit code 1 when a case failed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tests/hostile/run.ps1 -Exe <kxrun.exe> [-Only <name>] [-OutDir <folder>]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Only = "",
    [string]$OutDir = (Join-Path $env:TEMP "kx-hostile")
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not ("KxHostilePeak" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class KxHostilePeak {
    [StructLayout(LayoutKind.Sequential)]
    struct Counters {
        public uint cb; public uint PageFaultCount;
        public UIntPtr PeakWorkingSetSize; public UIntPtr WorkingSetSize;
        public UIntPtr QuotaPeakPagedPoolUsage; public UIntPtr QuotaPagedPoolUsage;
        public UIntPtr QuotaPeakNonPagedPoolUsage; public UIntPtr QuotaNonPagedPoolUsage;
        public UIntPtr PagefileUsage; public UIntPtr PeakPagefileUsage;
    }
    [DllImport("psapi.dll", SetLastError = true)]
    static extern bool GetProcessMemoryInfo(IntPtr process, out Counters counters, uint size);
    // The peak working set of the process, in bytes; -1 when Windows does not give it.
    public static long PeakWorkingSet(IntPtr process) {
        Counters c;
        if (!GetProcessMemoryInfo(process, out c, (uint)Marshal.SizeOf(typeof(Counters)))) { return -1; }
        return (long)c.PeakWorkingSetSize.ToUInt64();
    }
}
"@
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$made = Join-Path $OutDir "made"
$lines = @()
$failed = 0
foreach ($row in Get-Content -LiteralPath (Join-Path $here "cases.tsv") -Encoding UTF8) {
    if ($row.StartsWith("#") -or $row.Trim() -eq "") { continue }
    $name, $expected, $seconds, $mb, $source, $options, $peakmb = $row.Split([char]9)
    if ($Only -ne "" -and $name -ne $Only) { continue }
    if ($source.StartsWith("made/") -and -not (Test-Path -LiteralPath (Join-Path $made "index.txt"))) {
        # The streamed inputs, some hundreds of MB, are made once, by a stylesheet, rather than kept in the repository.
        & $Exe xslt --out ('"' + (Join-Path $made "index.txt") + '"') ('"' + (Join-Path $here "stream-inputs.xsl") + '"') | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "stream-inputs.xsl could not make the streamed inputs in $made" }
    }
    $sheet = Join-Path $here ($name.Split(".")[0] + ".xsl")
    if (-not (Test-Path -LiteralPath $sheet)) { $sheet = Join-Path $made ($name.Split(".")[0] + ".xsl") }
    $arguments = @("xslt", "--limit-mb", $mb, "--limit-seconds", $seconds)
    if ($options -and $options -ne "-") {
        foreach ($o in $options.Split(" ")) { $arguments += $o.Replace("{out}", ('"' + (Join-Path $OutDir "$name.xml") + '"')) }
    }
    $arguments += ('"' + $sheet + '"')
    if ($source.StartsWith("made/")) { $arguments += ('"' + (Join-Path $made $source.Substring(5)) + '"') }
    elseif ($source -ne "-") { $arguments += ('"' + (Join-Path $here $source) + '"') }
    $log = Join-Path $OutDir "$name.out"
    $err = Join-Path $OutDir "$name.err"
    $p = Start-Process -FilePath $Exe -ArgumentList $arguments -RedirectStandardOutput $log -RedirectStandardError $err -PassThru -WindowStyle Hidden
    # Without its handle read now, the process forgets its exit code.
    $null = $p.Handle
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $peak = 0L
    $killed = ""
    $most = ([long]$mb * 3 + 100) * 1MB
    if ($peakmb -and $peakmb -ne "-") { $most = [long]$peakmb * 1MB }
    while (-not $p.HasExited) {
        Start-Sleep -Milliseconds 100
        try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $peak) { $peak = $p.PeakWorkingSet64 } } catch {}
        if ($peak -gt $most) { $killed = "memory"; try { $p.Kill() } catch {}; break }
        if ($watch.Elapsed.TotalSeconds -gt ([int]$seconds + 5)) { $killed = "time"; try { $p.Kill() } catch {}; break }
    }
    $p.WaitForExit()
    $took = $watch.Elapsed.TotalSeconds
    # The handle read above keeps the ended process's counters: its peak, also between two looks of the watch.
    $counted = [KxHostilePeak]::PeakWorkingSet($p.Handle)
    if ($counted -gt $peak) { $peak = $counted }
    $code = $p.ExitCode
    $text = ""
    foreach ($f in @($log, $err)) { if (Test-Path -LiteralPath $f) { $t = Get-Content -LiteralPath $f -Raw -Encoding UTF8; if ($t) { $text += $t } } }
    $codes = $expected.Split("|")
    $found = $codes | Where-Object { $_ -ne "OK" -and $text.Contains($_) } | Select-Object -First 1
    if ($killed -ne "") { $verdict = "FAIL killed:$killed" }
    elseif ($peak -gt $most) { $verdict = "FAIL peak past " + ($most / 1MB) + " MB" }
    elseif ($code -eq 0) { if ($codes -contains "OK") { $verdict = "pass OK" } else { $verdict = "FAIL ended without an error" } }
    elseif ($code -ne 1) { $verdict = "FAIL crashed with exit code $code" }
    elseif ($found) { $verdict = "pass $found" }
    else { $verdict = "FAIL another error: " + $text.Substring(0, [Math]::Min(120, $text.Length)).Replace([string][char]10, " ").Replace([string][char]13, "") }
    if ($verdict.StartsWith("FAIL")) { $failed += 1 }
    $line = "{0}|{1}|{2:n1}s|{3:n0} MB|{4:n2}" -f $name, $verdict, $took, ($peak / 1MB), ($peak / ([long]$mb * 1MB))
    Write-Host $line
    $lines += $line
}
$lines | Set-Content -LiteralPath (Join-Path $OutDir "summary.txt") -Encoding UTF8
if ($failed -gt 0) { Write-Host "$failed case(s) failed"; exit 1 }
exit 0
