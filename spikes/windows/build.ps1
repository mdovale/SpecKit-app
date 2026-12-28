# Build the relocatable Windows engine bundle.
# Paths are parameters. A tool Python may download wheels. The bundle uses
# only the embeddable CPython that this script unpacks.

param(
    [Parameter(Mandatory = $true)][string]$ScratchDir,
    [Parameter(Mandatory = $true)][string]$EngineDir,
    [Parameter(Mandatory = $true)][string]$SpeckitWheel,
    [Parameter(Mandatory = $true)][string]$RedistDir,
    [string]$CacheDir = "",
    [string]$ToolPython = "py -3.13"
)

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$build = Join-Path $here "build.py"

$argsList = @(
    $build,
    "--scratch", $ScratchDir,
    "--engine", $EngineDir,
    "--speckit-wheel", $SpeckitWheel,
    "--redist-dir", $RedistDir
)
if ($CacheDir) { $argsList += @("--cache", $CacheDir) }

if ($ToolPython -eq "py -3.13") {
    & py -3.13 @argsList
} else {
    & $ToolPython @argsList
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
