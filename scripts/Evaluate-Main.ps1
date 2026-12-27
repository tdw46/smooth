[CmdletBinding()]
param(
    [string[]]$FeatureBranch = @(),
    [switch]$Install,
    [string]$Toolchain = 'stable'
)

$ErrorActionPreference = 'Stop'
function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE) { throw "$Program $($Arguments -join ' ') failed ($LASTEXITCODE)" }
}

function Get-CleanMain {
    if ((Invoke-Checked git @('branch', '--show-current')) -ne 'main') { throw 'Switch to main first.' }
    if (Invoke-Checked git @('status', '--porcelain')) { throw 'Commit or stash pending changes first.' }
    Invoke-Checked git @('rev-parse', 'HEAD')
}

function Invoke-SmoothCommand([string]$Path, [string]$Flag) {
    $process = Start-Process -FilePath $Path -ArgumentList $Flag -WindowStyle Hidden -PassThru
    if (!$process.WaitForExit(30000) -or $process.ExitCode) { throw "Check $Flag before retrying." }
}

function Test-SmoothTrial([string]$Path) {
    $trial = Join-Path $env:LOCALAPPDATA ("Smooth\trials\" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $trial | Out-Null
    try {
        $env:SMOOTH_HOME = $trial
        $env:SMOOTH_TEST = '1'
        $env:SMOOTH_SCREEN = '0'
        Set-Content -LiteralPath "$trial\config.toml" -Encoding Ascii -Value @(
            '[general]', 'welcomed = true', 'updates = false', '[feeds]', 'clipboard = false'
        )
        $process = Start-Process -FilePath $Path -ArgumentList '--try' -PassThru
        if ($process.WaitForExit(2500)) { throw "Early exit in trial at $trial" }
        Invoke-SmoothCommand $Path '--quit'
        if (!$process.WaitForExit(10000) -or $process.ExitCode -or (Test-Path -LiteralPath "$trial\crash.txt")) {
            throw "Inspect failed trial at $trial"
        }
        $dir = Get-Item -LiteralPath $trial
        if (!$dir.LinkType -and $dir.Parent.FullName -eq "$env:LOCALAPPDATA\Smooth\trials") {
            foreach ($name in 'config.toml', 'store.toml', 'smooth.log') {
                $item = Join-Path $dir.FullName $name
                if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
            }
            if (!(Get-ChildItem -LiteralPath $dir.FullName -Force)) { [IO.Directory]::Delete($dir.FullName, $false) }
        }
    } finally {
        Remove-Item Env:SMOOTH_HOME, Env:SMOOTH_TEST, Env:SMOOTH_SCREEN -ErrorAction SilentlyContinue
    }
}

Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    if ($env:SMOOTH_HOME -or $env:SMOOTH_TEST -or $env:SMOOTH_SCREEN -or $env:CARGO_TARGET_DIR) {
        throw 'Run from a normal Windows session using the default target directory.'
    }
    $revision = Get-CleanMain
    foreach ($name in $FeatureBranch) {
        if ($name -notmatch '^(feature|integration|plan|maintenance)/[a-z0-9-]+$') { throw "Invalid branch $name" }
        $ref = "refs/heads/$name"
        Invoke-Checked git @('show-ref', '--verify', '--quiet', $ref)
        Invoke-Checked git @('merge', '--no-ff', '--no-edit', $ref)
        $revision = Get-CleanMain
    }

    Invoke-Checked cargo @("+$Toolchain", 'fmt', '--all', '--check')
    Invoke-Checked cargo @("+$Toolchain", 'clippy', '--workspace', '--all-targets', '--profile', 'fast', '--locked', '--', '-D', 'warnings')
    Invoke-Checked cargo @("+$Toolchain", 'test', '--workspace', '--profile', 'fast', '--locked')
    Invoke-Checked cargo @("+$Toolchain", 'build', '--release', '--locked', '-p', 'smooth-shell')
    $release = (Resolve-Path -LiteralPath '.\target\release\smooth.exe').Path
    Test-SmoothTrial $release
    if ((Get-CleanMain) -ne $revision) { throw 'Main changed during the build.' }
    $hash = (Get-FileHash -LiteralPath $release).Hash
    Write-Output "Verified main $revision SHA256 $hash"
    if (!$Install) { return }

    $installed = Join-Path $env:LOCALAPPDATA 'Programs\Smooth\smooth.exe'
    $previous = (Get-FileHash -LiteralPath $installed).Hash
    if ($previous -ne $hash) {
        $backup = Join-Path (Split-Path -Parent $installed) "smooth-before-$($previous.Substring(0,12)).exe"
        if (!(Test-Path -LiteralPath $backup)) { [IO.File]::Copy($installed, $backup) }
        if ((Get-FileHash -LiteralPath $backup).Hash -ne $previous) { throw 'Check rollback copy.' }
        Write-Output "Rollback available at $backup"
        Invoke-SmoothCommand $release '--install'
    }
    if ((Get-FileHash -LiteralPath $installed).Hash -ne $hash) { throw 'Verify installed executable.' }
    $running = Get-CimInstance Win32_Process -Filter "Name='smooth.exe'" | Where-Object {
        $_.ExecutablePath -eq $installed -and $_.CommandLine -notmatch '--(guard|watch|quit|install|try)'
    }
    if (!$running) { throw 'Check the installed Smooth session.' }
    [PSCustomObject]@{ Revision = $revision; SHA256 = $hash; Installed = $installed } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path (Split-Path -Parent $installed) 'evaluation.json') -Encoding UTF8
    Write-Output "Running main $revision"
} finally {
    Pop-Location
}
