[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$MithrilZip,
    [Parameter(Mandatory)][string]$SevenZip,
    [string]$NanaZip,
    [string]$WinRAR,
    [ValidateRange(1, 10)][int]$Runs = 3,
    [ValidateRange(1, 64)][int]$Threads = 2
)

$ErrorActionPreference = 'Stop'
$app = (Resolve-Path -LiteralPath $MithrilZip).ProviderPath
$engine = (Resolve-Path -LiteralPath $SevenZip).ProviderPath
$extractors = @(
    @{ Name = 'MithrilZip'; Executable = $app }
    @{ Name = '7-Zip'; Executable = $engine }
)
if ($NanaZip) { $extractors += @{ Name = 'NanaZip'; Executable = (Resolve-Path -LiteralPath $NanaZip).ProviderPath } }
if ($WinRAR) { $extractors += @{ Name = 'WinRAR'; Executable = (Resolve-Path -LiteralPath $WinRAR).ProviderPath } }

if (!('MithrilZipBenchmarkJob' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public sealed class MithrilZipBenchmarkJob : IDisposable {
    [StructLayout(LayoutKind.Sequential)]
    private struct BasicLimits {
        public long ProcessTime, JobTime;
        public uint Flags;
        public UIntPtr MinWorkingSet, MaxWorkingSet;
        public uint ProcessLimit;
        public UIntPtr Affinity;
        public uint Priority, SchedulingClass;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct IoCounters {
        public ulong Reads, Writes, Other, ReadBytes, WriteBytes, OtherBytes;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct ExtendedLimits {
        public BasicLimits Basic;
        public IoCounters Io;
        public UIntPtr ProcessLimit, JobLimit, PeakProcessMemory, PeakJobMemory;
    }
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode)]
    private static extern IntPtr CreateJobObject(IntPtr attributes, string name);
    [DllImport("kernel32.dll")]
    private static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll")]
    private static extern bool QueryInformationJobObject(IntPtr job, int infoClass, out ExtendedLimits limits, uint size, IntPtr returnedLength);
    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    private IntPtr handle;
    public MithrilZipBenchmarkJob(IntPtr process) {
        handle = CreateJobObject(IntPtr.Zero, null);
        if (handle != IntPtr.Zero && !AssignProcessToJobObject(handle, process)) Dispose();
    }
    public double? PeakCommitMiB() {
        if (handle == IntPtr.Zero || !QueryInformationJobObject(handle, 9, out var limits, (uint)Marshal.SizeOf<ExtendedLimits>(), IntPtr.Zero)) return null;
        return Math.Round(limits.PeakJobMemory.ToUInt64() / 1048576.0, 1);
    }
    public void Dispose() {
        if (handle != IntPtr.Zero) { CloseHandle(handle); handle = IntPtr.Zero; }
    }
}
'@
}

function Invoke-BenchmarkProcess([string]$Executable, [string[]]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($Executable)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.Environment['MITHRILZIP_7ZIP'] = $engine
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($info)
    $job = $null
    try {
        $job = [MithrilZipBenchmarkJob]::new($process.Handle)
        $output = $process.StandardOutput.ReadToEndAsync()
        $errors = $process.StandardError.ReadToEndAsync()
        if (!$process.WaitForExit(30000)) {
            $process.Kill($true)
            $process.WaitForExit()
            throw "$Executable did not complete the sample within 30 seconds."
        }
        $timer.Stop()
        if ($process.ExitCode -ne 0) {
            throw "$Executable exited with $($process.ExitCode). $($errors.GetAwaiter().GetResult()) $($output.GetAwaiter().GetResult())"
        }
        [pscustomobject]@{ WallMs = [Math]::Round($timer.Elapsed.TotalMilliseconds, 1); PeakCommitMiB = $job.PeakCommitMiB(); Output = $output.GetAwaiter().GetResult() }
    } finally {
        if ($job) { $job.Dispose() }
        $process.Dispose()
    }
}

$temp = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).ProviderPath
$sandbox = Join-Path $temp ('mithrilzip-bench-' + [Guid]::NewGuid().ToString('N'))
$files = Join-Path $sandbox 'fixture'
New-Item -ItemType Directory -Path $files -Force | Out-Null
try {
    $buffer = [byte[]]::new(1MB)
    $random = [Random]::new(42)
    $large = [IO.File]::Create((Join-Path $files 'large.bin'))
    try {
        foreach ($block in 1..64) {
            if ($block % 2 -eq 1) { $random.NextBytes($buffer) }
            $large.Write($buffer, 0, $buffer.Length)
        }
    } finally { $large.Dispose() }
    $small = Join-Path $files 'notes'
    New-Item -ItemType Directory -Path $small | Out-Null
    foreach ($number in 1..256) {
        [IO.File]::WriteAllText((Join-Path $small "note-$number.txt"), ('MithrilZip benchmark fixture. ' * 256))
    }
    $fixtureHashes = @{}
    Get-ChildItem -LiteralPath $files -File -Recurse | ForEach-Object {
        $fixtureHashes[$_.Name] = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
    }

    foreach ($format in 'zip', '7z') {
        $archive = Join-Path $sandbox "fixture.$format"
        $null = Invoke-BenchmarkProcess $engine @('a', "-t$format", '-mx=3', '--', $archive, $files)
        foreach ($run in 1..$Runs) {
            $order = if ($run % 2 -eq 1) { $extractors } else { $extractors[($extractors.Count-1)..0] }
            foreach ($extractor in $order) {
                $destination = Join-Path $sandbox "$format-$run-$($extractor.Name)"
                New-Item -ItemType Directory -Path $destination | Out-Null
                $arguments = switch ($extractor.Name) {
                    'MithrilZip' { '--batch-cli', '--dest', $destination, '--threads', "$Threads", '--', $archive }
                    'WinRAR' { 'x', '-y', '-o-', '-inul', "-mt$Threads", $archive, "$destination\" }
                    default { 'x', '-y', "-mmt=$Threads", "-o$destination", '--', $archive }
                }
                $measure = Invoke-BenchmarkProcess $extractor.Executable $arguments
                $extracted = @(Get-ChildItem -LiteralPath $destination -File -Recurse)
                if ($extracted.Count -ne $fixtureHashes.Count) { throw "$($extractor.Name) returned an unexpected file count." }
                foreach ($item in $extracted) {
                    if ($fixtureHashes[$item.Name] -ne (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash) {
                        throw "$($extractor.Name) did not restore the expected contents of $($item.Name)."
                    }
                }
                [pscustomobject]@{ Format = $format; Run = $run; Extractor = $extractor.Name; Threads = $Threads; WallMs = $measure.WallMs; PeakCommitMiB = $measure.PeakCommitMiB; Files = $extracted.Count }
            }
        }
    }
} finally {
    $testDirectory = Get-Item -LiteralPath $sandbox -Force -ErrorAction SilentlyContinue
    if ($testDirectory -and $testDirectory.FullName -eq $sandbox -and $testDirectory.Parent.FullName -eq $temp -and
        !($testDirectory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $testDirectory.FullName -Recurse -Force
    }
}
