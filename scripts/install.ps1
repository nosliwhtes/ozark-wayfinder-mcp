# Ozark Wayfinder installer — Windows (PowerShell 5+)
# Installs the binary, creates a vault + config, and wires MCP clients.
# Core server needs nothing else. qmd (semantic search) is installed by default; -NoQmd skips it.
param(
    [string] $Vault = "$env:USERPROFILE\Wayfinder",
    [switch] $WithQmd,
    [switch] $NoQmd,
    [switch] $NoClients
)
$ErrorActionPreference = "Stop"
$WantQmd = -not $NoQmd

$Repo = "nosliwhtes/ozark-wayfinder-mcp"
$BinDir = if ($env:WAYFINDER_BIN_DIR) { $env:WAYFINDER_BIN_DIR } else { "$env:LOCALAPPDATA\wayfinder" }
$Version = if ($env:WAYFINDER_VERSION) { $env:WAYFINDER_VERSION } else { "latest" }

$Arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "AMD64" { "x86_64-pc-windows-msvc" }
    "ARM64" { "aarch64-pc-windows-msvc" }
    default { throw "unsupported architecture: $env:PROCESSOR_ARCHITECTURE" }
}

$Url = if ($env:WAYFINDER_URL) {
    $env:WAYFINDER_URL
} elseif ($Version -eq "latest") {
    "https://github.com/$Repo/releases/latest/download/wayfinder-$Arch.zip"
} else {
    "https://github.com/$Repo/releases/download/$Version/wayfinder-$Arch.zip"
}

New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
$Tmp = New-Item -ItemType Directory -Force -Path (Join-Path $env:TEMP ("wayfinder-" + [guid]::NewGuid()))
$Exe = $null
try {
    Write-Host "downloading wayfinder ($Arch)..."
    $Zip = Join-Path $Tmp "wayfinder.zip"
    try {
        Invoke-WebRequest -Uri $Url -OutFile $Zip -UseBasicParsing
        Expand-Archive -Path $Zip -DestinationPath $Tmp -Force
        Copy-Item -Path (Join-Path $Tmp "wayfinder.exe") -Destination (Join-Path $BinDir "wayfinder.exe") -Force
        $Exe = Join-Path $BinDir "wayfinder.exe"
    } catch {
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw "download failed and cargo is not installed: $Url" }
        Write-Host "download failed; building from source with cargo..."
        $src = Split-Path -Parent $PSScriptRoot
        Push-Location $src
        try { cargo build --release --locked; if ($LASTEXITCODE -ne 0) { throw "cargo build failed" } } finally { Pop-Location }
        Copy-Item -Path (Join-Path $src "target\release\wayfinder.exe") -Destination (Join-Path $BinDir "wayfinder.exe") -Force
        $Exe = Join-Path $BinDir "wayfinder.exe"
    }
} finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}

& $Exe version

function Test-NodeOk {
    $node = Get-Command node -ErrorAction SilentlyContinue
    if (-not $node) { return $false }
    try {
        $v = "$(& node -p "process.versions.node" 2>$null)".Trim()
        $parts = $v.Split('.')
        $major = [int]$parts[0]; $minor = [int]$parts[1]
        return ($major -gt 20 -or ($major -eq 20 -and $minor -ge 17))
    } catch { return $false }
}

if ($WantQmd) {
    if ((Get-Command qmd -ErrorAction SilentlyContinue) -and (Test-NodeOk)) {
        Write-Host "qmd already installed"
    } else {
        if (-not (Test-NodeOk)) {
            # Private Node in %LOCALAPPDATA%\node — no admin needed. winget is only a fallback.
            $ver = "v22.14.0"
            $dest = Join-Path $env:LOCALAPPDATA "node"
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            $archive = Join-Path $dest "node.zip"
            Write-Host "installing private Node $ver to $dest (no admin)..."
            try {
                Invoke-WebRequest -Uri "https://nodejs.org/dist/$ver/node-$ver-win-x64.zip" -OutFile $archive -UseBasicParsing
                tar -xf $archive -C $dest --strip-components=1
                Remove-Item $archive -Force -ErrorAction SilentlyContinue
                $env:Path = "$dest;$env:Path"
                $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
                if ($userPath -notlike "*$dest*") {
                    [Environment]::SetEnvironmentVariable("Path", "$userPath;$dest", "User")
                }
            } catch {
                if (Get-Command winget -ErrorAction SilentlyContinue) {
                    Write-Host "download failed; installing Node.js LTS via winget..."
                    winget install --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements --silent
                    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [Environment]::GetEnvironmentVariable("Path", "User")
                }
            }
        }
        if ((Test-NodeOk) -and (Get-Command npm -ErrorAction SilentlyContinue)) {
            Write-Host "installing qmd via npm (user prefix)..."
            if ($env:Path -notlike "*$BinDir*") { $env:Path = "$BinDir;$env:Path" }
            npm install -g @tobilu/qmd --prefix $BinDir
            if (Get-Command qmd -ErrorAction SilentlyContinue) {
                Write-Host "qmd $(qmd --version) installed"
            } else {
                Write-Host "qmd install failed; rerun: npm install -g @tobilu/qmd --prefix `"$BinDir`""
            }
        } else {
            Write-Host "qmd skipped: Node 20.17+ unavailable. Install Node from nodejs.org, then: npm install -g @tobilu/qmd --prefix `"$BinDir`""
        }
    }
}

Write-Host "creating vault at $Vault"
$initArgs = @('init', '--vault', $Vault)
if ($WantQmd) { $initArgs += '--qmd' } else { $initArgs += '--no-qmd' }
& $Exe @initArgs 2>&1 | Where-Object { $_ -match '^(qmd|obsidian|schedule): ' } | ForEach-Object { Write-Host $_ }

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$BinDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$BinDir", "User")
    Write-Host "added $BinDir to your user PATH (open a new terminal to use it)"
}

if (-not $NoClients) {
    $CodexDir = Join-Path $env:USERPROFILE ".codex"
    New-Item -ItemType Directory -Force -Path $CodexDir | Out-Null
    $CodexCfg = Join-Path $CodexDir "config.toml"
    $existing = if (Test-Path $CodexCfg) { Get-Content -Raw $CodexCfg } else { "" }
    if ($existing -notmatch "(?m)^\[mcp_servers\.ozark-wayfinder\]") {
        Add-Content -Path $CodexCfg -Value "`n[mcp_servers.ozark-wayfinder]`ncommand = `"$($Exe.Replace('\','\\'))`"`nargs = [`"serve`"]"
        Write-Host "wired ChatGPT desktop / Codex: $CodexCfg"
    } else {
        Write-Host "ChatGPT desktop / Codex already configured"
    }

    $ClaudeDir = Join-Path $env:APPDATA "Claude"
    if (Test-Path $ClaudeDir) {
        $ClaudeCfg = Join-Path $ClaudeDir "claude_desktop_config.json"
        $data = if (Test-Path $ClaudeCfg) { Get-Content -Raw $ClaudeCfg | ConvertFrom-Json } else { [pscustomobject]@{} }
        if (-not $data.PSObject.Properties.Name.Contains("mcpServers")) {
            $data | Add-Member -MemberType NoteProperty -Name mcpServers -Value ([pscustomobject]@{})
        }
        $entry = [pscustomobject]@{ command = $Exe; args = @("serve") }
        if ($data.mcpServers.PSObject.Properties.Name.Contains("ozark-wayfinder")) {
            $data.mcpServers."ozark-wayfinder" = $entry
        } else {
            $data.mcpServers | Add-Member -MemberType NoteProperty -Name "ozark-wayfinder" -Value $entry
        }
        $data | ConvertTo-Json -Depth 10 | Set-Content -Path $ClaudeCfg -Encoding UTF8
        Write-Host "wired Claude Desktop: $ClaudeCfg"
    }
}

Write-Host ""
Write-Host "done. restart ChatGPT desktop (or Claude) to load the server."
Write-Host "open your vault: `"$Exe`" open"
Write-Host "check it: `"$Exe`" doctor"
Write-Host "put Markdown in $Vault\00 - Inbox\ (or anywhere in the vault)"
