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
    # Where the Python runner's launchers were, on the PATH.
    $OldBin = Join-Path $Base 'bin'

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
    Get-ChildItem -Path $Dest, $OldBin -Filter '*.old' -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    # In $Dest, so each file moves into place with a rename.
    $tmp = Join-Path $Dest ('.download-' + [Guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    try {
        $sums = @{}
        $list = Join-Path $tmp 'SHA256SUMS'
        try { Invoke-WebRequest -UseBasicParsing -Uri "$Source/bin/SHA256SUMS" -OutFile $list -ErrorAction Stop }
        catch { Say "Couldn't download SHA256SUMS from $Source/bin. Check your connection and try again."; return }
        foreach ($line in Get-Content $list) {
            $hash, $name = $line.Trim() -split '\s+', 2
            if ($name) { $sums[$name.TrimStart('*')] = $hash.ToLower() }
        }
        foreach ($file in $Files) {
            $asset = $file[1]
            $out = Join-Path $tmp $asset
            try { Invoke-WebRequest -UseBasicParsing -Uri "$Source/bin/$asset" -OutFile $out -ErrorAction Stop }
            catch { Say "Couldn't download $asset from $Source/bin. Check your connection and try again."; return }
            if (-not $sums[$asset]) {
                Say "SHA256SUMS from $Source/bin has no checksum for $asset. Run this again in a minute."
                return
            }
            if ((Get-FileHash -Algorithm SHA256 $out).Hash.ToLower() -ne $sums[$asset]) {
                Say "$asset doesn't match its checksum in SHA256SUMS: the download broke, or a new version was being published. Run this again in a minute."
                return
            }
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

    # The old name, openherd-run, runs it too, so commands copied before still work: a small
    # launcher in place of the runner's files under that name.
    Set-Content -Encoding ASCII (Join-Path $Dest 'openherd-run.cmd') '@"%~dp0openherd.exe" %*'
    foreach ($old in @('openherd-run.exe', 'openherd-run-box')) {
        $file = Join-Path $Dest $old
        if (Test-Path $file) { Remove-Running $file }
    }

    # The Python runner's files, from before openherd was one binary. Its gate reads its
    # script from gate\ while it runs, and drops its rules if the file goes, so gate\ stays until
    # it stops.
    foreach ($old in @('openherd-run', 'ui.py', '__pycache__', 'agent')) {
        Remove-Item -Recurse -Force (Join-Path $Dest $old) -ErrorAction SilentlyContinue
    }
    $gate = docker inspect -f '{{.State.Running}}{{.Config.Cmd}}' openherd-gate 2>$null
    # No gate yet is no failure: the install doesn't end on docker's exit code.
    $global:LASTEXITCODE = 0
    if (-not ("$gate" -match '^true.*gate\.py')) {
        Remove-Item -Recurse -Force (Join-Path $Dest 'gate') -ErrorAction SilentlyContinue
    }
    foreach ($old in @('openherd-run.cmd', 'openherd-run.exe')) {
        $file = Join-Path $OldBin $old
        if (Test-Path $file) { Remove-Running $file }
    }
    if ((Test-Path $OldBin) -and -not (Get-ChildItem -Force $OldBin)) {
        Remove-Item -Force $OldBin -ErrorAction SilentlyContinue
    }
    Say "openherd is installed in $Dest."

    # openherd.exe by name, in new terminals: $Dest on the PATH, in place of the Python runner's
    # folder.
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @(($userPath -split ';') | Where-Object { $_ -and $_ -ne $OldBin })
    $added = $parts -notcontains $Dest
    if ($added) { $parts += $Dest }
    if (($parts -join ';') -ne $userPath) {
        [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
    }
    if ($added) { Say "Added $Dest to your PATH: new terminals run openherd by name." }
    $here = @(($env:Path -split ';') | Where-Object { $_ -and $_ -ne $OldBin -and $_ -ne $Dest })
    $env:Path = (@($Dest) + $here) -join ';'

    if ($Rest -and $Rest.Count -gt 0) {
        & (Join-Path $Dest 'openherd.exe') @Rest
    } else {
        Say "Next: on a project's page, pick your agent under Help build and paste the command it gives."
    }
}

Install-OpenHerdRun -Rest $args
