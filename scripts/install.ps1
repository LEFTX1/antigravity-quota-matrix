# Antigravity Quota Monitor (quota-matrix) — Windows One-Line Installer
# Usage: irm https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/scripts/install.ps1 | iex

$ErrorActionPreference = "Stop"

$RepoSlug = "LEFTX1/antigravity-quota-matrix"
$ZipUrl   = "https://github.com/$RepoSlug/archive/refs/heads/main.zip"
$TargetDir = Join-Path $env:USERPROFILE ".gemini\config\plugins\quota-matrix"
$TempDir   = Join-Path $env:TEMP ("qm_install_" + [Guid]::NewGuid().ToString("N"))

Write-Host "==> Installing Antigravity Quota Monitor (quota-matrix)..." -ForegroundColor Cyan

try {
    New-Item -ItemType Directory -Force -Path $TempDir | Out-Null
    $ZipPath = Join-Path $TempDir "repo.zip"
    Write-Host "    Downloading latest main archive..."
    Invoke-WebRequest -Uri $ZipUrl -OutFile $ZipPath -UseBasicParsing

    $ExtractDir = Join-Path $TempDir "extracted"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $SrcDir = (Get-ChildItem -Path $ExtractDir -Directory | Select-Object -First 1).FullName
    if (-not $SrcDir -or -not (Test-Path (Join-Path $SrcDir "plugin.json"))) {
        throw "Downloaded archive does not contain plugin.json"
    }

    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null

    $CopyFiles = @("plugin.json", "README.md", "LICENSE", "mcp_config.json", "hooks.json")
    foreach ($f in $CopyFiles) {
        $s = Join-Path $SrcDir $f
        if (Test-Path $s) {
            Copy-Item -Path $s -Destination (Join-Path $TargetDir $f) -Force
        }
    }

    $CopyDirs = @("assets", "bin", "docs", "rust", "scripts", "skills", "ui")
    foreach ($d in $CopyDirs) {
        $s = Join-Path $SrcDir $d
        $dest = Join-Path $TargetDir $d
        if (Test-Path $s) {
            if (Test-Path $dest) { Remove-Item -Path $dest -Recurse -Force }
            Copy-Item -Path $s -Destination $dest -Recurse -Force
        }
    }

    Write-Host "    Installed plugin files to: $TargetDir"

    $BinPath = Join-Path $TargetDir "bin\quota-matrix.exe"
    if (-not (Test-Path $BinPath) -and (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Write-Host "    Building Rust binary via cargo build --release ..."
        Push-Location $TargetDir
        cargo build --release --manifest-path rust/Cargo.toml
        if ($LASTEXITCODE -eq 0 -and (Test-Path "rust\target\release\quota-matrix.exe")) {
            New-Item -ItemType Directory -Force -Path "bin" | Out-Null
            Copy-Item "rust\target\release\quota-matrix.exe" $BinPath -Force
        }
        Pop-Location
    }
    if (Test-Path $BinPath) {
        Write-Host "    Native Rust binary ready (zero Python dependency)." -ForegroundColor Green
    } else {
        Write-Warning "Native binary not found at $BinPath and cargo is not installed."
    }

    $AgyBin = Get-Command agy -ErrorAction SilentlyContinue
    $AgyFallback = Join-Path $env:LOCALAPPDATA "agy\bin\agy.exe"
    $HasAgy = ($null -ne $AgyBin) -or (Test-Path $AgyFallback)

    Write-Host ""
    Write-Host "Done! Next steps / 下一步：" -ForegroundColor Cyan
    Write-Host "  1. Restart Antigravity (or reload the plugin in Customizations > Installed)."
    if (-not $HasAgy) {
        Write-Host "  2. Install official Antigravity CLI (required for compliant agy usage --json):" -ForegroundColor Yellow
        Write-Host "     irm https://antigravity.google/cli/install.ps1 | iex"
        Write-Host "  3. Ask Antigravity: '打开额度监控面板' or open '额度监控' from the sidebar."
    } else {
        Write-Host "  2. Official agy CLI detected; quota sync uses `agy usage --json` + `agy login --status`." -ForegroundColor Green
        Write-Host "  3. Ask Antigravity: '打开额度监控面板' or open '额度监控' from the sidebar."
    }
    Write-Host "  4. Existing local quota state & token cache (if any) were preserved."
}
finally {
    if (Test-Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
