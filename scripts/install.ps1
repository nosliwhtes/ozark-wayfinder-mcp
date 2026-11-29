# Ozark Wayfinder installer — Windows (PowerShell 5+)
# Installs the binary, creates a vault + config, and wires MCP clients.
# Core server needs nothing else. Optional qmd (semantic search) via -WithQmd.
param(
    [string] $Vault = "$env:USERPROFILE\Wayfinder",
    [switch] $WithQmd,
    [switch] $NoClients
)
$ErrorActionPreference = "Stop"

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

Write-Host "creating vault at $Vault"
& $Exe init --vault $Vault | Out-Null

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

if ($WithQmd) {
    if (Get-Command qmd -ErrorAction SilentlyContinue) {
        Write-Host "qmd already installed"
    } else {
        if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
            if (Get-Command winget -ErrorAction SilentlyContinue) {
                Write-Host "installing Node.js LTS via winget..."
                winget install --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements --silent
                $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [Environment]::GetEnvironmentVariable("Path", "User")
            } else {
                Write-Host "qmd skipped: install Node 18+ from nodejs.org, then: npm install -g @tobilu/qmd"
                return
            }
        }
        Write-Host "installing qmd via npm..."
        npm install -g @tobilu/qmd
    }
}

Write-Host ""
Write-Host "done. restart ChatGPT desktop (or Claude) to load the server."
Write-Host "check it: `"$Exe`" doctor"
Write-Host "put Markdown in $Vault\curated\"
