# Installs openherd on Windows: your AI agent works on an OpenHerd project from a locked box on
# this computer. Sets up what it needs (Docker Desktop), asking you first.
#
#   irm https://openherd.ai/run.ps1 | iex                                       install or update
#   & ([scriptblock]::Create((irm https://openherd.ai/run.ps1))) join 'LINK'   and add your agent
#
# On a Mac or Linux, use: curl -fsSL https://openherd.ai/run.sh | sh

function Install-OpenHerdRun {
    param([string[]] $Rest)
    # Not 'Stop': Windows PowerShell 5.1 then fails on any native command's stderr.
    $ErrorActionPreference = 'Continue'
    $ProgressPreference = 'SilentlyContinue'
    $Site = if ($env:OPENHERD_SITE) { $env:OPENHERD_SITE } else { 'https://openherd.ai' }
    $Source = if ($env:OPENHERD_RUN_SOURCE) { $env:OPENHERD_RUN_SOURCE } else { "$Site/run" }
    $Base = if ($env:OPENHERD_HOME) { $env:OPENHERD_HOME } else { Join-Path $HOME '.openherd' }
    $Dest = Join-Path $Base 'runner'

    function Say($Text) { Write-Host $Text }
    function Ask($Question) {
        $answer = Read-Host "$Question [Y/n]"
        return ($answer -eq '' -or $answer -match '^(y|yes)$')
    }
    function Refresh-Path {
        $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
            [Environment]::GetEnvironmentVariable('Path', 'User')
    }
    function Has($Name) { [bool](Get-Command $Name -ErrorAction SilentlyContinue) }
    # Removes a file. A program that's running (openherd.exe in an agent's window, say) can't
    # be removed, but it can be renamed: it moves aside, and goes at the next install.
    function Remove-Running($File) {
        Remove-Item -Force $File -ErrorAction SilentlyContinue
        if (Test-Path $File) {
            $aside = (Split-Path -Leaf $File) + '.' + [Guid]::NewGuid() + '.old'
            Rename-Item -Force $File $aside -ErrorAction SilentlyContinue
        }
    }

    # Downloads the release's file $Name to $tmp. Gives nothing when it came; else why not, and
    # whether to wait (Wait): the release doesn't have it (404) while a new version is published.
    function Get-Asset($Name) {
        try { Invoke-WebRequest -UseBasicParsing -Uri "$Source/bin/$Name" -OutFile (Join-Path $tmp $Name) -ErrorAction Stop }
        catch {
            $response = $_.Exception.Response
            return @{
                Wait = [bool]($response -and [int]$response.StatusCode -eq 404)
                Text = "Couldn't download $Name from $Source/bin. Check your connection and try again."
            }
        }
    }
    # Downloads SHA256SUMS and each of $Files to $tmp, and checks each against it. Gives nothing
    # when all came and match; else why not, as Get-Asset does. A file SHA256SUMS doesn't list or
    # that doesn't match it is waited for too: a new version is being published.
    function Get-Release {
        $why = Get-Asset 'SHA256SUMS'
        if ($why) { return $why }
        $sums = @{}
        foreach ($line in Get-Content (Join-Path $tmp 'SHA256SUMS')) {
            $hash, $name = $line.Trim() -split '\s+', 2
            if ($name) { $sums[$name.TrimStart('*')] = $hash.ToLower() }
        }
        foreach ($file in $Files) {
            $asset = $file[1]
            $why = Get-Asset $asset
            if ($why) { return $why }
            if (-not $sums[$asset]) {
                return @{ Wait = $true; Text = "SHA256SUMS from $Source/bin has no checksum for $asset. Run this again in a minute." }
            }
            if ((Get-FileHash -Algorithm SHA256 (Join-Path $tmp $asset)).Hash.ToLower() -ne $sums[$asset]) {
                return @{ Wait = $true; Text = "$asset doesn't match its checksum in SHA256SUMS: the download broke, or a new version was being published. Run this again in a minute." }
            }
        }
    }

    # The processor, as Windows itself has it: an x64 PowerShell on an Arm computer says AMD64.
    $machine = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' -ErrorAction SilentlyContinue).PROCESSOR_ARCHITECTURE
    if (-not $machine) { $machine = $env:PROCESSOR_ARCHITECTURE }
    $cpu = switch ($machine) { 'AMD64' { 'x86_64' } 'ARM64' { 'aarch64' } default { $null } }
    if (-not $cpu) {
        Say "openherd runs on 64-bit Intel, AMD and Arm processors, and this computer has $machine."
        return
    }
    # Each file's name here, and in the release: this computer's build, and the box's, which runs
    # Linux on the same kind of processor.
    $Files = @(
        @('openherd.exe', "openherd-$cpu-pc-windows-msvc.exe"),
        @('openherd-box', "openherd-$cpu-unknown-linux-musl"))

    if (-not (Has 'docker')) {
        if ((Has 'winget') -and (Ask 'Docker is missing. Install Docker Desktop now with winget?')) {
            winget install -e --id Docker.DockerDesktop
            Refresh-Path
        }
        if (-not (Has 'docker')) {
            Say 'Install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, then run this again.'
            return
        }
    }
    docker info *> $null
    if ($LASTEXITCODE -ne 0) {
        $desktop = Join-Path $env:ProgramFiles 'Docker\Docker\Docker Desktop.exe'
        if (Test-Path $desktop) {
            Say 'Starting Docker Desktop. The first time, accept its terms in its window…'
            Start-Process $desktop
        }
        for ($i = 0; $i -lt 90; $i++) {
            Start-Sleep -Seconds 2
            docker info *> $null
            if ($LASTEXITCODE -eq 0) { break }
        }
        if ($LASTEXITCODE -ne 0) {
            Say "Docker isn't running. Start Docker Desktop, wait until it says it's running (a restart of Windows may be needed the first time), then run this again."
            return
        }
    }
    if ((docker info --format '{{.OSType}}' 2>$null) -ne 'linux') {
        Say 'Docker runs Windows containers. Switch it: right-click the Docker icon by the clock, choose Switch to Linux containers, then run this again.'
        return
    }

    # Windows PowerShell 5.1 on an older .NET offers only TLS versions that GitHub refuses.
    $tls = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    try { [Net.ServicePointManager]::SecurityProtocol = $tls } catch {}
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Get-ChildItem -Path $Dest -Filter '*.old' -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    # In $Dest, so each file moves into place with a rename.
    $tmp = Join-Path $Dest ('.download-' + [Guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    try {
        # CI replaces the release's files one at a time on every push to main (runner-release.yml),
        # so for a few minutes after one, a file can be missing or not match SHA256SUMS yet: then
        # it fetches them all again, every 15 seconds for up to 6 minutes, before it gives up.
        for ($tries = 0; ; $tries++) {
            $why = Get-Release
            if (-not $why) { break }
            if (-not $why.Wait -or $tries -ge 24) { Say $why.Text; return }
            if ($tries -eq 0) { Say 'A new version of openherd is being published. Waiting for it to settle (up to 6 minutes)…' }
            Start-Sleep -Seconds 15
        }
        foreach ($file in $Files) {
            $to = Join-Path $Dest $file[0]
            Remove-Running $to
            Move-Item -Force (Join-Path $tmp $file[1]) $to -ErrorAction SilentlyContinue
            if (-not (Test-Path (Join-Path $tmp $file[1])) -and (Test-Path $to)) { continue }
            Say "Couldn't replace $to. Close openherd's windows, then run this again."
            return
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    # Where updates come from: here, whatever site a project's link names.
    Set-Content -Encoding ASCII (Join-Path $Dest 'source') $Source

    Say "openherd is installed in $Dest."

    # openherd.exe by name, in new terminals: $Dest on the PATH.
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @(($userPath -split ';') | Where-Object { $_ })
    $added = $parts -notcontains $Dest
    if ($added) { $parts += $Dest }
    if (($parts -join ';') -ne $userPath) {
        [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
    }
    if ($added) { Say "Added $Dest to your PATH: new terminals run openherd by name." }
    $here = @(($env:Path -split ';') | Where-Object { $_ -and $_ -ne $Dest })
    $env:Path = (@($Dest) + $here) -join ';'

    if ($Rest -and $Rest.Count -gt 0) {
        & (Join-Path $Dest 'openherd.exe') @Rest
    } else {
        Say "Next: on a project's page, pick your agent under Help build and paste the command it gives."
    }
}

Install-OpenHerdRun -Rest $args
