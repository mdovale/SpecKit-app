# Run the Windows engine-bundle checks.
# Checks 1-8 use the bundle interpreter. Check 9 uses PowerShell so the
# bundle folder is not locked by the checker process, and so a Store tool
# interpreter cannot report a redirected Local AppData folder.

param(
    [Parameter(Mandatory = $true)][string]$ScratchDir,
    [string]$RuntimeDir = "",
    [string]$Reference = "",
    [string]$Checks = "1,2,3,4,5,6,7,8,9",
    [string]$ToolPython = "py -3.13"
)

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$check = Join-Path $here "check.py"
if (-not $RuntimeDir) { $RuntimeDir = Join-Path $ScratchDir "runtime" }
$bundlePython = Join-Path $RuntimeDir "python.exe"

$wanted = $Checks.Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ }
$bundleChecks = $wanted | Where-Object { $_ -ne "9" }
$runRemoval = $wanted -contains "9"

function Get-MatplotlibCandidates {
    $local = Join-Path $env:USERPROFILE "AppData\Local"
    @(
        (Join-Path $local "matplotlib"),
        (Join-Path $env:USERPROFILE ".matplotlib"),
        (Join-Path $env:TEMP "matplotlib")
    )
}

function Get-MtimeNs([datetime]$utc) {
    $epoch = [datetime]::SpecifyKind([datetime]"1970-01-01", "Utc")
    return [string](($utc - $epoch).Ticks * 100)
}

function Get-MatplotlibPathSnapshot([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) {
        return @{ exists = $false; files = @() }
    }
    $item = Get-Item -LiteralPath $Path -Force
    $files = @()
    if (-not $item.PSIsContainer) {
        $files += @{
            name = $item.Name
            size = [int64]$item.Length
            mtime_ns = Get-MtimeNs $item.LastWriteTimeUtc
        }
    } else {
        Get-ChildItem -LiteralPath $Path -Recurse -Force -File |
            Sort-Object { $_.FullName.Substring($Path.Length).Replace("\", "/") } |
            ForEach-Object {
                $relative = $_.FullName.Substring($Path.Length).TrimStart("\", "/")
                $files += @{
                    name = $relative.Replace("\", "/")
                    size = [int64]$_.Length
                    mtime_ns = Get-MtimeNs $_.LastWriteTimeUtc
                }
            }
    }
    return @{ exists = $true; files = $files }
}

function Write-MatplotlibSnapshot([string]$Taken) {
    $reports = Join-Path $ScratchDir "reports"
    New-Item -ItemType Directory -Force $reports | Out-Null
    $paths = [ordered]@{}
    foreach ($candidate in Get-MatplotlibCandidates) {
        $paths[$candidate] = Get-MatplotlibPathSnapshot $candidate
    }
    $snapshot = [ordered]@{ taken = $Taken; paths = $paths }
    $snapshot | ConvertTo-Json -Depth 6 |
        Set-Content -LiteralPath (Join-Path $reports "matplotlib-before.json") -Encoding utf8
}

function Read-MatplotlibSnapshot {
    $path = Join-Path $ScratchDir "reports\matplotlib-before.json"
    if (Test-Path -LiteralPath $path) {
        return Get-Content -LiteralPath $path -Raw | ConvertFrom-Json
    }
    # Without an earlier snapshot, any Matplotlib folder counts as left behind.
    return [pscustomobject]@{ taken = $null; paths = [pscustomobject]@{} }
}

function Test-FileListEqual($Left, $Right) {
    $leftFiles = @($Left)
    $rightFiles = @($Right)
    if ($leftFiles.Count -ne $rightFiles.Count) { return $false }
    for ($i = 0; $i -lt $leftFiles.Count; $i++) {
        if ($leftFiles[$i].name -ne $rightFiles[$i].name) { return $false }
        if ([int64]$leftFiles[$i].size -ne [int64]$rightFiles[$i].size) { return $false }
        if ([string]$leftFiles[$i].mtime_ns -ne [string]$rightFiles[$i].mtime_ns) { return $false }
    }
    return $true
}

if (@($bundleChecks).Count -gt 0) {
    $snapshotPath = Join-Path $ScratchDir "reports\matplotlib-before.json"
    if (-not (Test-Path -LiteralPath $snapshotPath)) {
        Write-MatplotlibSnapshot "before_checks"
    }
    $argsList = @(
        "-I", "-B", $check,
        "--scratch", $ScratchDir,
        "--runtime", $RuntimeDir,
        "--checks", ($bundleChecks -join ",")
    )
    if ($Reference) { $argsList += @("--reference", $Reference) }
    & $bundlePython @argsList
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

if ($runRemoval) {
    Write-Output "check 9 start"
    $snapshot = Read-MatplotlibSnapshot
    if (Test-Path $RuntimeDir) {
        Get-ChildItem -LiteralPath $RuntimeDir -Recurse -Force | ForEach-Object {
            $_.Attributes = $_.Attributes -band (-bnot [IO.FileAttributes]::ReadOnly)
        }
        Remove-Item -LiteralPath $RuntimeDir -Recurse -Force
    }
    Get-ChildItem -LiteralPath $ScratchDir -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -like "runtime-*" -or $_.Name -like "cache-*" -or $_.Name -like "copy path*" } |
        ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force }
    $zipPath = Join-Path $ScratchDir "engine-bundle.zip"
    $leftovers = @()
    $presentBefore = @()
    foreach ($candidate in Get-MatplotlibCandidates) {
        $previous = $snapshot.paths.$candidate
        if ($null -eq $previous) {
            $previous = [pscustomobject]@{ exists = $false; files = @() }
        }
        $current = Get-MatplotlibPathSnapshot $candidate
        $previousExists = [bool]$previous.exists
        $currentExists = [bool]$current.exists
        if (-not $previousExists -and -not $currentExists) { continue }
        $unchanged = $previousExists -and $currentExists -and (
            Test-FileListEqual $previous.files $current.files
        )
        if ($unchanged) {
            $presentBefore += $candidate
        } else {
            $leftovers += $candidate
        }
    }
    $result = [ordered]@{
        pass = (-not (Test-Path -LiteralPath $RuntimeDir)) -and (Test-Path -LiteralPath $zipPath) -and ($leftovers.Count -eq 0)
        runtime_removed = -not (Test-Path -LiteralPath $RuntimeDir)
        zip_left = Test-Path -LiteralPath $zipPath
        matplotlib_leftovers = $leftovers
        matplotlib_present_before = $presentBefore
        matplotlib_snapshot = $snapshot.taken
    }
    $result | ConvertTo-Json
    if (-not $result.pass) {
        Write-Output "check 9 fail"
        exit 1
    }
    Write-Output "check 9 pass"
}
