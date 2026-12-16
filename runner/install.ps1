# Installs openherd-run on Windows: your AI agent works on an OpenHerd project from a locked box
# on this computer. Sets up what it needs (Docker Desktop, Python 3), asking you first.
#
#   irm https://openherd.up.railway.app/run.ps1 | iex                                 install or update
#   & ([scriptblock]::Create((irm https://openherd.up.railway.app/run.ps1))) start 'LINK'   and add your agent
#
# On a Mac or Linux, use: curl -fsSL https://openherd.up.railway.app/run.sh | sh

function Install-OpenHerdRun {
    param([string[]] $Rest)
    # Not 'Stop': Windows PowerShell 5.1 then fails on any native command's stderr.
    $ErrorActionPreference = 'Continue'
    $ProgressPreference = 'SilentlyContinue'
    $Site = if ($env:OPENHERD_SITE) { $env:OPENHERD_SITE } else { 'https://openherd.up.railway.app' }
    $Source = if ($env:OPENHERD_RUN_SOURCE) { $env:OPENHERD_RUN_SOURCE } else { "$Site/run" }
    $Base = if ($env:OPENHERD_HOME) { $env:OPENHERD_HOME } else { Join-Path $HOME '.openherd' }
    $Dest = Join-Path $Base 'runner'
    $Bin = Join-Path $Base 'bin'
    $Files = @('openherd-run', 'gate/gate.py', 'agent/Dockerfile', 'agent/entrypoint.sh',
        'agent/grok-managed.toml', 'agent/opencode.json', 'agent/tmux.conf')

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

    # A real Python 3.8+, not the Microsoft Store stub; its full path.
    function Find-Python {
        foreach ($try in @(@('py', '-3'), @('python'), @('python3'))) {
            if (-not (Has $try[0])) { continue }
            # No quotes in the code: Windows PowerShell 5.1 mangles them in native arguments.
            $args_ = @($try | Select-Object -Skip 1) + @('-c', 'import sys; print(sys.executable * (sys.version_info >= (3, 8)))')
            try { $exe = (& $try[0] @args_ 2>$null | Select-Object -Last 1) } catch { $exe = $null }
            if ($exe -and (Test-Path $exe)) { return $exe }
        }
        return $null
    }

    $python = Find-Python
    if (-not $python) {
        if ((Has 'winget') -and (Ask 'Python 3 is missing. Install it now with winget?')) {
            winget install -e --id Python.Python.3.12
            Refresh-Path
            $python = Find-Python
        }
        if (-not $python) {
            Say 'Install Python 3 (https://www.python.org/downloads/windows/), then run this again.'
            return
        }
    }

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

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('openherd-' + [Guid]::NewGuid())
    try {
        foreach ($f in $Files) {
            $out = Join-Path $tmp $f
            New-Item -ItemType Directory -Force -Path (Split-Path $out) | Out-Null
            try { Invoke-WebRequest -UseBasicParsing -Uri "$Source/$f" -OutFile $out -ErrorAction Stop }
            catch { Say "Couldn't download $f from $Source. Check your connection and try again."; return }
        }
        New-Item -ItemType Directory -Force -Path $Dest, $Bin | Out-Null
        # An older version's files in agent/ would change the box.
        Remove-Item -Recurse -Force (Join-Path $Dest 'agent') -ErrorAction SilentlyContinue
        Copy-Item -Recurse -Force (Join-Path $tmp '*') $Dest
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    $runner = Join-Path $Dest 'openherd-run'
    Set-Content -Encoding ASCII -Path (Join-Path $Bin 'openherd-run.cmd') -Value "@echo off`r`n`"$python`" `"$runner`" %*"
    # An openherd-run.exe too, which comes first: through a .cmd, Windows PowerShell 5.1 cuts a
    # link at its &. Made by pip's own script maker; the .cmd stays when that isn't there.
    $stub = Join-Path ([IO.Path]::GetTempPath()) ('openherd-stub-' + [Guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $stub | Out-Null
    Set-Content -Encoding ASCII -Path (Join-Path $stub 'openherd-run') -Value "#!/usr/bin/env python3`nimport runpy`nrunpy.run_path(r'$runner', run_name='__main__')"
    $make = 'import sys; from pip._vendor.distlib.scripts import ScriptMaker; m = ScriptMaker(sys.argv[1], sys.argv[2]); m.clobber = True; m.variants = {str()}; m.make(sys.argv[3])'
    & $python -c $make $stub $Bin 'openherd-run' 2>$null
    Remove-Item -Recurse -Force $stub -ErrorAction SilentlyContinue
    Say "openherd-run is installed in $Dest."

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (($userPath -split ';') -contains $Bin)) {
        [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ";$Bin").TrimStart(';'), 'User')
        Say "Added $Bin to your PATH: new terminals run openherd-run by name."
    }
    if (-not (($env:Path -split ';') -contains $Bin)) { $env:Path += ";$Bin" }

    if ($Rest -and $Rest.Count -gt 0) {
        & $python $runner @Rest
    } else {
        Say "Next: on your project's page, copy the Locked box line or a prompt, then run: openherd-run start"
    }
}

Install-OpenHerdRun -Rest $args
