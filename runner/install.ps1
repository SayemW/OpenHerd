# Installs openherd on Windows: your AI agent works on an OpenHerd project from a locked box on
# this computer. Sets up what it needs (Docker, in WSL, when there's none), asking you first.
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

    # Windows PowerShell 5.1 on an older .NET offers only TLS versions that GitHub refuses.
    $tls = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    try { [Net.ServicePointManager]::SecurityProtocol = $tls } catch {}

    # Docker: Docker that's here is used as it is, and Docker Desktop if it's installed. Else
    # (or with OPENHERD_DOCKER=wsl, which asks for it already) OpenHerd sets up its own, asking
    # first: Docker Engine in a small Linux of its own in WSL, Windows' own Linux. That Linux sees
    # none of this computer's drives and can't start its programs: openherd.exe shares only its
    # state folder with it.
    $Desktop = Join-Path $env:ProgramFiles 'Docker\Docker\Docker Desktop.exe'
    $Wsl = Join-Path $Base 'wsl'
    $State = Join-Path $Base 'state'
    $Ours = Test-Path (Join-Path $Wsl 'ext4.vhdx')
    # What wsl.exe says itself, in UTF-8.
    $env:WSL_UTF8 = '1'
    function In-Linux { & wsl.exe -d OpenHerd -u root --exec @args }
    function Engine { if ($Ours) { In-Linux docker @args } else { & docker @args } }
    function Docker-Runs {
        if (-not $Ours -and -not (Has 'docker')) { return $false }
        Engine info *> $null
        return ($LASTEXITCODE -eq 0)
    }

    # Turns WSL on, all of it, with Windows' OK; a restart follows, then this again. Never true:
    # the rest waits for the restart.
    function Enable-Wsl {
        Say 'Turning on WSL, Windows'' own Linux. Windows asks for your OK, in a window of its own…'
        try {
            $on = Start-Process wsl.exe -ArgumentList '--install', '--no-distribution' -Verb RunAs -Wait -PassThru -ErrorAction Stop
        } catch {
            Say "WSL isn't on: $($_.Exception.Message). Run this again to turn it on."
            return $false
        }
        if ($on.ExitCode -ne 0) {
            Say "WSL didn't turn on (wsl --install said $($on.ExitCode)). Run this again, or install Docker Desktop (https://www.docker.com/products/docker-desktop)."
            return $false
        }
        Say 'WSL is on. Restart Windows, then paste the same command again: it carries on from here.'
        return $false
    }

    # WSL, then OpenHerd's Linux in it (Alpine's smallest, checked against its checksum).
    function New-OpenHerdLinux {
        if ([Environment]::OSVersion.Version.Build -lt 19041) {
            Say 'Docker needs Windows 10 version 2004 or later, or Windows 11. Update Windows, then run this again.'
            return $false
        }
        if (-not $wanted -and ([Console]::IsInputRedirected -or -not (Ask 'Docker is missing. Set it up now? (OpenHerd''s own Docker, in WSL: no app or window, and about 80 MB to download)'))) {
            Say 'Docker is missing. Run this again to set it up, or install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, and run this again.'
            return $false
        }
        if (-not (Test-Path (Join-Path $env:ProgramFiles 'WSL\wsl.exe'))) { return (Enable-Wsl) }
        $linux = @{
            x86_64 = 'b1382140c8e6c1b83d2aa7a1e2f1ea96d049110e9e75f79ea64af63ec0fa5a53'
            aarch64 = 'ec3045bc27d4fdb0a6f4405f7f8a71058477832225c03f853f062e949d442964'
        }
        $url = "https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/$cpu/alpine-minirootfs-3.25.1-$cpu.tar.gz"
        $tmp = Join-Path $Dest ('.download-' + [Guid]::NewGuid())
        New-Item -ItemType Directory -Force -Path $tmp | Out-Null
        try {
            $tar = Join-Path $tmp 'linux.tar.gz'
            try { Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $tar -ErrorAction Stop }
            catch { Say "Couldn't download Linux for Docker from $url. Check your connection and try again."; return $false }
            if ((Get-FileHash -Algorithm SHA256 $tar).Hash.ToLower() -ne $linux[$cpu]) {
                Say "The Linux for Docker from $url doesn't match its checksum: the download broke. Run this again."
                return $false
            }
            Say 'Setting up OpenHerd''s Docker: its Linux first…'
            $said = (& wsl.exe --import OpenHerd $Wsl $tar --version 2 2>&1 | Out-String).Trim()
            if ($LASTEXITCODE -ne 0) {
                Remove-Item -Recurse -Force $Wsl -ErrorAction SilentlyContinue
                Say "WSL couldn't set up OpenHerd's Linux: $said"
                if ($said -match 'Virtual Machine Platform') { return (Enable-Wsl) }
                Say 'If it says virtualization is off, turn it on in this computer''s firmware (BIOS/UEFI) settings: Docker Desktop needs it too. Then run this again.'
                return $false
            }
        } finally {
            Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
        }
        return $true
    }

    # Docker Engine in OpenHerd's Linux, from Alpine's signed packages, and openherd-engine, which
    # openherd.exe starts it with. Done again when openherd-engine changes (its first line's number).
    function Set-OpenHerdDocker {
        In-Linux grep -qx '# openherd-engine 1' /usr/local/bin/openherd-engine *> $null
        if ($LASTEXITCODE -eq 0) { return $true }
        Say 'Setting up OpenHerd''s Docker: Docker Engine…'
        $setup = @'
set -e
apk add --no-cache -q docker docker-cli-buildx
cat > /usr/local/bin/openherd-engine <<'EOF'
#!/bin/sh
# openherd-engine 1
# Starts Docker, sharing OpenHerd's state folder ($1, as Windows has it) at /mnt/openherd-state,
# and runs as long as Docker does. With Docker running already, it ends at once.
[ "$1" = --locked ] || exec flock -n /run/openherd-engine.lock "$0" --locked "$@"
shift
mkdir -p /mnt/openherd-state
mountpoint -q /mnt/openherd-state || mount -t drvfs "$1" /mnt/openherd-state -o metadata
exec dockerd >/var/log/openherd-engine.log 2>&1
EOF
chmod 755 /usr/local/bin/openherd-engine
cat > /etc/wsl.conf <<'EOF'
# OpenHerd's Docker: no drives of this computer, no Windows programs. openherd-engine shares
# OpenHerd's state folder, and nothing else.
[automount]
enabled = false
mountFsTab = false
[interop]
enabled = false
appendWindowsPath = false
[user]
default = root
EOF
'@
        $code = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($setup.Replace("`r`n", "`n")))
        In-Linux /bin/sh -c "echo $code | base64 -d | sh"
        if ($LASTEXITCODE -ne 0) {
            Say 'Setting up Docker Engine in OpenHerd''s Linux failed (above). Check your connection, then run this again.'
            return $false
        }
        # Its settings hold from its next start.
        wsl.exe --terminate OpenHerd *> $null
        return $true
    }

    $wanted = $env:OPENHERD_DOCKER -eq 'wsl'
    if (-not $Ours -and ($wanted -or (-not (Test-Path $Desktop) -and -not (Docker-Runs)))) {
        if (-not (New-OpenHerdLinux)) { return }
        $Ours = $true
    }
    if ($Ours -and -not (Set-OpenHerdDocker)) { return }
    if (-not (Docker-Runs)) {
        if ($Ours) {
            Say 'Starting Docker (OpenHerd''s, in WSL)…'
            New-Item -ItemType Directory -Force -Path $State | Out-Null
            # It runs on after this window closes, as long as Docker does.
            Start-Process wsl.exe -WindowStyle Hidden -ArgumentList '-d', 'OpenHerd', '-u', 'root', '--exec', '/usr/local/bin/openherd-engine', "`"$State`""
        } elseif (Test-Path $Desktop) {
            Say 'Starting Docker Desktop. The first time, accept its terms in its window…'
            Start-Process $Desktop
        }
        for ($i = 0; $i -lt 90; $i++) {
            Start-Sleep -Seconds 2
            # Docker Desktop, just installed, puts docker on the PATH of new windows only.
            if (-not $Ours) { Refresh-Path }
            if (Docker-Runs) { break }
        }
        if (-not (Docker-Runs)) {
            if ($Ours) {
                $log = (In-Linux tail -n 5 /var/log/openherd-engine.log 2>&1 | Out-String).Trim()
                Say "OpenHerd's Docker in WSL didn't start. What it said last:`n$log`nRun this again. All it said: wsl -d OpenHerd -u root --exec cat /var/log/openherd-engine.log"
            } else {
                Say "Docker isn't running. Start Docker Desktop, wait until it says it's running (a restart of Windows may be needed the first time), then run this again."
            }
            return
        }
    }
    if (-not $Ours -and (docker info --format '{{.OSType}}' 2>$null) -ne 'linux') {
        Say 'Docker runs Windows containers. Switch it: right-click the Docker icon by the clock, choose Switch to Linux containers, then run this again.'
        return
    }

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

    # openherd.exe by name, in new terminals: $Dest at the end of the user's own PATH. It's read
    # and written as the registry has it, so the other entries keep their variables
    # (%USERPROFILE%), and the value its kind.
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    $userPath = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (@($userPath -split ';') -notcontains $Dest) {
        $kind = if ($userPath) { $key.GetValueKind('Path') } else { 'ExpandString' }
        $before = if ($userPath -and -not $userPath.EndsWith(';')) { "$userPath;" } else { $userPath }
        $key.SetValue('Path', "$before$Dest", $kind)
        # Removing a variable that isn't there tells running programs that the settings changed.
        [Environment]::SetEnvironmentVariable('OPENHERD_ADDED', $null, 'User')
        Say "Added $Dest to your PATH: new terminals run openherd by name."
    }
    $here = @(($env:Path -split ';') | Where-Object { $_ -and $_ -ne $Dest })
    $env:Path = (@($Dest) + $here) -join ';'

    if ($Rest -and $Rest.Count -gt 0) {
        & (Join-Path $Dest 'openherd.exe') @Rest
    } else {
        Say "Next: on a project's page, pick your agent under Help build and paste the command it gives."
    }
}

Install-OpenHerdRun -Rest $args
