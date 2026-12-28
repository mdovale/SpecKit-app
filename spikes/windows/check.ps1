# Run the Windows engine-bundle checks.
# Checks 1-8 use the bundle interpreter. Check 9 uses the tool Python so the
# bundle folder is not locked by the checker process.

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

if (@($bundleChecks).Count -gt 0) {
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
    # Use PowerShell for removal. A Store tool interpreter can report a
    # virtualized Local AppData folder that this process did not write.
    Write-Output "check 9 start"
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
    $local = Join-Path $env:USERPROFILE "AppData\Local"
    $leftovers = @()
    foreach ($candidate in @(
            (Join-Path $local "matplotlib"),
            (Join-Path $env:USERPROFILE ".matplotlib"),
            (Join-Path $env:TEMP "matplotlib")
        )) {
        if (Test-Path -LiteralPath $candidate) { $leftovers += $candidate }
    }
    $result = [ordered]@{
        pass = (-not (Test-Path -LiteralPath $RuntimeDir)) -and (Test-Path -LiteralPath $zipPath) -and ($leftovers.Count -eq 0)
        runtime_removed = -not (Test-Path -LiteralPath $RuntimeDir)
        zip_left = Test-Path -LiteralPath $zipPath
        matplotlib_leftovers = $leftovers
    }
    $result | ConvertTo-Json
    if (-not $result.pass) {
        Write-Output "check 9 fail"
        exit 1
    }
    Write-Output "check 9 pass"
}
