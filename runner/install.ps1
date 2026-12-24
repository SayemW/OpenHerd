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
    # This function's own text, to run again after a restart.
    $Me = ${function:Install-OpenHerdRun}

    function Say($Text) { Spun; Write-Host $Text }

    # Shows $Text with a spinner and how long it's taking, until Spun: something slow is running,
    # as openherd's own checklist shows it. Where no one is looking, only $Text.
    $Spinner = @{}
    function Spin($Text) {
        Spun
        if ([Console]::IsOutputRedirected) { Write-Host "$Text…"; return }
        $space = [runspacefactory]::CreateRunspace($Host)
        $space.Open()
        $Spinner.Turn = [hashtable]::Synchronized(@{ On = $true })
        $Spinner.Shell = [powershell]::Create()
        $Spinner.Shell.Runspace = $space
        $Spinner.Run = $Spinner.Shell.AddScript($Turning).AddArgument($Text).AddArgument($Spinner.Turn).BeginInvoke()
    }
    # Takes the spinner off, and says what's done ($Done), if given.
    function Spun($Done) {
        if ($Spinner.Shell) {
            $Spinner.Turn.On = $false
            try { [void]$Spinner.Shell.EndInvoke($Spinner.Run) } catch {}
            $Spinner.Shell.Runspace.Dispose()
            $Spinner.Shell.Dispose()
            $Spinner.Clear()
        }
        if ($Done) {
            Write-Host -NoNewline '  '
            Write-Host -NoNewline -ForegroundColor Green $(if ($env:WT_SESSION) { [char]0x2713 } else { [char]0x221A })
            Write-Host " $Done"
        }
    }
    # The spinner itself, beside what's slow. Its frames are ones the console's font has: outside
    # Windows Terminal, that's plain lines.
    $Turning = {
        param($Text, $Turn)
        $frames = if ($env:WT_SESSION) {
            [char[]](0x280B, 0x2819, 0x2839, 0x2838, 0x283C, 0x2834, 0x2826, 0x2827, 0x2807, 0x280F)
        } else { [char[]]'|/-\' }
        $began = Get-Date
        for ($i = 0; $Turn.On; $i++) {
            # Cut to fit the window: a longer line would wrap, and leave a copy behind at every turn.
            $cols = [Math]::Max($Host.UI.RawUI.WindowSize.Width - 5, 10)
            $time = " $([int][Math]::Floor(((Get-Date) - $began).TotalSeconds))s"
            $line = $Text.Substring(0, [Math]::Min($Text.Length, [Math]::Max($cols - $time.Length - 1, 0)))
            Write-Host -NoNewline "`r  "
            Write-Host -NoNewline -ForegroundColor Yellow $frames[$i % $frames.Length]
            Write-Host -NoNewline " $("$line$([char]0x2026)$time".PadRight($cols))"
            Start-Sleep -Milliseconds 100
        }
        Write-Host -NoNewline "`r$(' ' * ($cols + 4))`r"
    }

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

    # Turns WSL on, all of it, with Windows' OK: true once it did.
    function Enable-Wsl {
        Spin 'Turning on WSL, Windows'' own Linux: Windows asks for your OK'
        try {
            $on = Start-Process wsl.exe -ArgumentList '--install', '--no-distribution' -Verb RunAs -Wait -PassThru -ErrorAction Stop
        } catch {
            Say "WSL isn't on yet: Windows didn't get your OK ($($_.Exception.Message.TrimEnd('.'))). Run this again, and choose Yes when Windows asks: its question closes after two minutes."
            return $false
        }
        if ($on.ExitCode -ne 0) {
            Say "WSL didn't turn on (wsl --install said $($on.ExitCode)). Run this again, or install Docker Desktop (https://www.docker.com/products/docker-desktop)."
            return $false
        }
        Spun 'WSL is on'
        return $true
    }

    # What WSL turned on starts with Windows, so this goes on by itself after a restart, as `podman
    # machine init` does: Windows runs what's in RunOnce, one time, when the person signs in. This
    # installer waits in a file, with what it was given, and nothing is asked twice.
    $Once = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce'
    function Restart-Windows {
        function Quote($Word) { "'" + $Word.Replace("'", "''") + "'" }
        $next = Join-Path $Base 'after-restart.ps1'
        $lines = @('Remove-Item $PSCommandPath', 'Set-Location $HOME', "`$env:OPENHERD_DOCKER = 'wsl'", "`$env:OPENHERD_RESTARTED = '1'")
        foreach ($name in 'OPENHERD_SITE', 'OPENHERD_RUN_SOURCE', 'OPENHERD_HOME') {
            $value = [Environment]::GetEnvironmentVariable($name)
            if ($value) { $lines += "`$env:$name = $(Quote $value)" }
        }
        $given = @($Rest | Where-Object { $_ } | ForEach-Object { Quote $_ }) -join ', '
        $lines += "function Install-OpenHerdRun {$Me}", "Install-OpenHerdRun -Rest @($given)"
        New-Item -ItemType Directory -Force -Path $Base | Out-Null
        # With a mark that says it's UTF-8: Windows PowerShell reads it as such only then.
        [IO.File]::WriteAllText($next, ($lines -join "`n"), (New-Object Text.UTF8Encoding $true))
        if (-not (Test-Path $Once)) { New-Item -Force -Path $Once | Out-Null }
        Set-ItemProperty $Once OpenHerd "powershell -NoLogo -NoExit -ExecutionPolicy Bypass -File `"$next`""
        Say 'Windows has to restart once, to start WSL. After you sign in again, this goes on by itself.'
        if (Ask 'Restart now? Save your work first') { shutdown.exe /r /t 0 }
        else { Say 'Restart Windows when it suits you.' }
    }

    # WSL, then OpenHerd's Linux in it (Alpine's smallest, checked against its checksum).
    function New-OpenHerdLinux {
        if ([Environment]::OSVersion.Version.Build -lt 19041) {
            Say 'Docker needs Windows 10 version 2004 or later, or Windows 11. Update Windows, then run this again.'
            return $false
        }
        # Said before anything changes. A hypervisor that runs already means it's on.
        $off = 'Virtualization is off on this computer, and Docker needs it. Turn it on in the computer''s firmware (BIOS/UEFI) settings, where it''s called VT-x, AMD-V or SVM: https://aka.ms/enablevirtualization shows how. Then run this again.'
        if ($cpu -eq 'x86_64' -and (Get-CimInstance Win32_Processor).VirtualizationFirmwareEnabled -eq $false -and
            (Get-CimInstance Win32_ComputerSystem).HypervisorPresent -eq $false) { Say $off; return $false }
        if (-not $wanted -and ([Console]::IsInputRedirected -or -not (Ask 'Docker is missing. Set it up now? (OpenHerd''s own Docker, in WSL: no app or window, and about 80 MB to download)'))) {
            Say 'Docker is missing. Run this again to set it up, or install Docker Desktop (https://www.docker.com/products/docker-desktop), start it, and run this again.'
            return $false
        }
        $on = Test-Path (Join-Path $env:ProgramFiles 'WSL\wsl.exe')
        if (-not $on -and -not (Enable-Wsl)) { return $false }
        $linux = @{
            x86_64 = 'b1382140c8e6c1b83d2aa7a1e2f1ea96d049110e9e75f79ea64af63ec0fa5a53'
            aarch64 = 'ec3045bc27d4fdb0a6f4405f7f8a71058477832225c03f853f062e949d442964'
        }
        $url = "https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/$cpu/alpine-minirootfs-3.25.1-$cpu.tar.gz"
        $tmp = Join-Path $Dest ('.download-' + [Guid]::NewGuid())
        New-Item -ItemType Directory -Force -Path $tmp | Out-Null
        try {
            Spin 'Setting up a small Linux for Docker, in WSL'
            $tar = Join-Path $tmp 'linux.tar.gz'
            try { Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $tar -ErrorAction Stop }
            catch { Say "Couldn't download Linux for Docker from $url. Check your connection and try again."; return $false }
            if ((Get-FileHash -Algorithm SHA256 $tar).Hash.ToLower() -ne $linux[$cpu]) {
                Say "The Linux for Docker from $url doesn't match its checksum: the download broke. Run this again."
                return $false
            }
            $said = (& wsl.exe --import OpenHerd $Wsl $tar --version 2 2>&1 | ForEach-Object { "$_" } | Out-String).Trim()
            if ($LASTEXITCODE -ne 0) {
                Remove-Item -Recurse -Force $Wsl -ErrorAction SilentlyContinue
                # Windows can't run it yet: WSL is only partly on, or on since the last restart, or
                # virtualization is off. It's told by code: the words are in the person's language.
                if ($said -notmatch 'HCS/(HCS_E_HYPERV_NOT_INSTALLED|HCS_E_SERVICE_NOT_AVAILABLE|ERROR_NOT_SUPPORTED)') {
                    Say "WSL couldn't set up OpenHerd's Linux: $said"
                } elseif ($env:OPENHERD_RESTARTED) { Say $off }
                elseif (-not $on -or (Get-ItemProperty $Once -ErrorAction SilentlyContinue).OpenHerd -or (Enable-Wsl)) { Restart-Windows }
                return $false
            }
            Spun 'Docker has its Linux, in WSL'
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
        Spin 'Installing Docker in its Linux'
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
        $said = (In-Linux /bin/sh -c "echo $code | base64 -d | sh" 2>&1 | ForEach-Object { "$_" } | Out-String).Trim()
        if ($LASTEXITCODE -ne 0) {
            Say "Setting up Docker Engine in OpenHerd's Linux failed. Check your connection, then run this again. It said:`n$said"
            return $false
        }
        # Its settings hold from its next start.
        wsl.exe --terminate OpenHerd *> $null
        Spun 'Docker is installed'
        return $true
    }

    # However it ends, Ctrl+C too, no spinner is left turning.
    try {
        $wanted = $env:OPENHERD_DOCKER -eq 'wsl'
        if (-not $Ours -and ($wanted -or (-not (Test-Path $Desktop) -and -not (Docker-Runs)))) {
            if (-not (New-OpenHerdLinux)) { return }
            $Ours = $true
        }
        if ($Ours -and -not (Set-OpenHerdDocker)) { return }
        if (-not (Docker-Runs)) {
            if ($Ours) {
                Spin 'Starting Docker'
                New-Item -ItemType Directory -Force -Path $State | Out-Null
                # It runs on after this window closes, as long as Docker does.
                Start-Process wsl.exe -WindowStyle Hidden -ArgumentList '-d', 'OpenHerd', '-u', 'root', '--exec', '/usr/local/bin/openherd-engine', "`"$State`""
            } elseif (Test-Path $Desktop) {
                Spin 'Starting Docker Desktop (the first time, accept its terms in its window)'
                Start-Process $Desktop
            }
            for ($i = 0; $i -lt 90; $i++) {
                Start-Sleep -Seconds 2
                # Docker Desktop, just installed, puts docker on the PATH of new windows only.
                if (-not $Ours) { Refresh-Path }
                if (Docker-Runs) { break }
            }
            if (Docker-Runs) {
                Spun 'Docker is running'
            } else {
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
            Spin 'Downloading OpenHerd'
            for ($tries = 0; ; $tries++) {
                $why = Get-Release
                if (-not $why) { break }
                if (-not $why.Wait -or $tries -ge 24) { Say $why.Text; return }
                if ($tries -eq 0) { Spin 'A new version of OpenHerd is being published: waiting for it to settle (up to 6 minutes)' }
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

        Spun "OpenHerd is installed in $Dest"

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
            if (Test-Path (Join-Path (Split-Path $Dest) 'state\agents\*.json')) {
                # Restarting the box under agents at work is the update's to do, not this script's.
                Say "Your agents move to it by themselves, once they're all idle. To do it now: openherd update"
            } else {
                Say "Next: add an agent with its link: openherd join 'LINK'. On a project's page, pick your agent under Help build."
            }
        }
    } finally { Spun }
}

Install-OpenHerdRun -Rest $args
