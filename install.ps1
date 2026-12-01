$ErrorActionPreference = "Stop"

$Repo = "LEFTX1/antigravity-quota-matrix"
$Branch = "main"
$ZipUrl = "https://github.com/$Repo/archive/refs/heads/$Branch.zip"
$PluginsRoot = Join-Path $env:USERPROFILE ".gemini\config\plugins"
$TargetDir = Join-Path $PluginsRoot "quota-matrix"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("quota-matrix-install-" + [Guid]::NewGuid().ToString("N"))

Write-Host "==> Installing Antigravity Quota Monitor (额度监控)..." -ForegroundColor Cyan

try {
    New-Item -ItemType Directory -Force -Path $TempDir | Out-Null
    $ZipPath = Join-Path $TempDir "plugin.zip"

    Write-Host "    Downloading from $ZipUrl ..."
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $ZipUrl -OutFile $ZipPath -UseBasicParsing

    Expand-Archive -Path $ZipPath -DestinationPath $TempDir -Force
    $SourceRoot = Get-ChildItem -Path $TempDir -Directory | Select-Object -First 1 -ExpandProperty FullName
    if (-not $SourceRoot -or -not (Test-Path (Join-Path $SourceRoot "plugin.json"))) {
        throw "Downloaded archive does not contain plugin.json"
    }

    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null

    # Copy plugin files while preserving existing local data/ (e.g. state.json)
    $Files = @("plugin.json", "README.md", "CHANGELOG.md", "LICENSE", "requirements.txt", "pyproject.toml", "mcp_config.json", "hooks.json")
    foreach ($f in $Files) {
        $srcFile = Join-Path $SourceRoot $f
        if (Test-Path $srcFile) {
            Copy-Item -Path $srcFile -Destination (Join-Path $TargetDir $f) -Force
        }
    }

    $Dirs = @("assets", "scripts", "skills", "ui")
    foreach ($d in $Dirs) {
        $srcSub = Join-Path $SourceRoot $d
        if (Test-Path $srcSub) {
            $dstSub = Join-Path $TargetDir $d
            if (Test-Path $dstSub) {
                Remove-Item -Path $dstSub -Recurse -Force
            }
            Copy-Item -Path $srcSub -Destination $dstSub -Recurse -Force
        }
    }

    Write-Host "    Installed plugin files to: $TargetDir" -ForegroundColor Green

    $PyCmd = Get-Command python -ErrorAction SilentlyContinue
    if (-not $PyCmd) {
        $PyCmd = Get-Command python3 -ErrorAction SilentlyContinue
    }

    if ($PyCmd) {
        & $PyCmd.Source -c "import mcp" 2>$null
        if ($LASTEXITCODE -ne 0) {
            Write-Host "    Installing Python dependency: mcp ..."
            $ReqPath = Join-Path $TargetDir "requirements.txt"
            if (Test-Path $ReqPath) {
                & $PyCmd.Source -m pip install -q -r $ReqPath
            } else {
                & $PyCmd.Source -m pip install -q "mcp>=1.2.0"
            }
            if ($LASTEXITCODE -ne 0) {
                Write-Warning "Failed to auto-install 'mcp'. Please run: python -m pip install mcp"
            } else {
                Write-Host "    Python dependency 'mcp' is ready." -ForegroundColor Green
            }
        } else {
            Write-Host "    Python dependency 'mcp' already installed." -ForegroundColor Green
        }
    } else {
        Write-Warning "Python was not found in PATH. Please install Python 3.10+ and run: pip install mcp"
    }

    Write-Host ""
    Write-Host "Done! Next steps / 下一步：" -ForegroundColor Cyan
    Write-Host "  1. Restart Antigravity (or reload plugins in Customizations > Installed)."
    Write-Host "  2. Ask Gemini: '打开额度监控' or click '额度监控' in the sidebar / aux pane."
    Write-Host "  3. Local data (if any) in $TargetDir\data was preserved."
}
finally {
    if (Test-Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
