# Tries OpenHerd's own Docker on Windows for real, on a PC: CI's Windows machines can't run WSL 2.
# Installs with the installer of a branch (OPENHERD_CHECK_BRANCH, main by default), from
# OPENHERD_RUN_SOURCE if set, with OpenHerd's Docker in WSL even beside Docker Desktop
# (OPENHERD_DOCKER=wsl); builds the box and tries it; last, `openherd uninstall`, which asks first
# (with OPENHERD_CHECK_REMOVE=1 it doesn't: for a run that no one watches).
# Each line: ok, FAIL, or what it found;
# ~\openherd-check.txt keeps them all. When the installer stops (turning WSL on needs a restart),
# paste the same command again after.
#
#   $env:OPENHERD_CHECK_BRANCH = 'BRANCH'
#   irm https://raw.githubusercontent.com/openherd-ai/OpenHerd/BRANCH/runner/tests/windows-check.ps1 | iex

function Test-OpenHerdOnWindows {
    $ErrorActionPreference = 'Continue'
    $ProgressPreference = 'SilentlyContinue'
    $env:WSL_UTF8 = '1'
    $env:OPENHERD_DOCKER = 'wsl'
    $branch = if ($env:OPENHERD_CHECK_BRANCH) { $env:OPENHERD_CHECK_BRANCH } else { 'main' }
    $report = Join-Path $HOME 'openherd-check.txt'
    $seen = [System.Collections.Generic.List[string]]::new()
    $count = @{ fail = 0 }
    function Note($Text) { Write-Host $Text; $seen.Add([string]$Text) }
    function Check($What, $Ok, $Got) {
        if ($Ok) { Note "ok    $What" } else { Note "FAIL  $What$(if ($Got) { ': ' + $Got })"; $count.fail++ }
    }
    # What a program wrote, its errors too, as plain lines.
    function Text { (($input | ForEach-Object { "$_" }) -join "`n").Trim() }
    function In-Linux { & wsl.exe -d OpenHerd -u root --exec @args }
    function D { In-Linux docker @args }
    # What the box gets for an HTTP request: curl's arguments after the two.
    function Expect($What, $Want) {
        $got = D exec -u agent openherd-box curl -s -m 20 -o /dev/null -w '%{http_code}' @args 2>&1 | Text
        Check "$What ($Want)" ($got -eq $Want) $got
    }

    # Runs $Do as a person would, with this window as its own, and checks that the window never
    # stood still for long, which a person takes for stuck, and that each line began at the left:
    # none where the one before it ended.
    function Watch-Window($What, $Do) {
        $watch = [hashtable]::Synchronized(@{ On = $true; Most = 0.0; Line = ''; Stairs = '' })
        $space = [runspacefactory]::CreateRunspace($Host)
        $space.Open()
        $shell = [powershell]::Create()
        $shell.Runspace = $space
        $run = $shell.AddScript({
            param($Watch)
            $ui = $Host.UI.RawUI
            $was = ''
            $since = Get-Date
            while ($Watch.On) {
                $y = $ui.CursorPosition.Y
                $wide = $ui.BufferSize.Width
                $rows = New-Object System.Management.Automation.Host.Rectangle 0, ([Math]::Max($y - 3, 0)), ($wide - 1), $y
                $now = -join @(foreach ($cell in $ui.GetBufferContents($rows)) { $cell.Character })
                for ($i = $wide; $i + $wide -le $now.Length; $i += $wide) {
                    $line = $now.Substring($i, $wide).TrimEnd()
                    $began = $line.Length - $line.TrimStart().Length
                    if ($began -gt 6 -and $began -eq $now.Substring($i - $wide, $wide).TrimEnd().Length) { $Watch.Stairs = $line.Trim() }
                }
                if ("$y$now" -ne $was) { $was = "$y$now"; $since = Get-Date }
                $still = ((Get-Date) - $since).TotalSeconds
                if ($still -gt $Watch.Most) { $Watch.Most = $still; $Watch.Line = ($now -replace '\s+', ' ').Trim() }
                Start-Sleep -Milliseconds 200
            }
        }).AddArgument($watch).BeginInvoke()
        try { & $Do } finally {
            $watch.On = $false
            try { [void]$shell.EndInvoke($run) } catch { Note "(to know) The window couldn't be watched: $_" }
            $space.Dispose()
        }
        Check "the window never stood still for 5 s while $What (at most $([math]::Round($watch.Most, 1)) s)" ($watch.Most -gt 0 -and $watch.Most -lt 5) $watch.Line
        Check "each line began at the left while $What" (-not $watch.Stairs) $watch.Stairs
    }

    Note "openherd on Windows, $(Get-Date -Format s), branch $branch"
    $os = Get-CimInstance Win32_OperatingSystem
    Note "Windows: $($os.Caption) $($os.Version), $env:PROCESSOR_ARCHITECTURE, $([math]::Round($os.TotalVisibleMemorySize / 1MB)) GB"
    Note "Docker Desktop installed: $(Test-Path (Join-Path $env:ProgramFiles 'Docker\Docker\Docker Desktop.exe'))"
    if (Test-Path (Join-Path $env:ProgramFiles 'WSL\wsl.exe')) {
        Note "WSL: $(@(wsl.exe --version)[0..1] | Text)"
    } else {
        Note 'WSL: not on yet'
    }

    Note '--- The installer'
    $installer = [scriptblock]::Create((Invoke-RestMethod "https://raw.githubusercontent.com/openherd-ai/OpenHerd/$branch/runner/install.ps1"))
    Watch-Window 'it installed' { & $installer }
    $oh = Join-Path $HOME '.openherd\runner\openherd.exe'
    if (-not (Test-Path $oh) -or -not (Test-Path (Join-Path $HOME '.openherd\wsl\ext4.vhdx'))) {
        Note 'The installer stopped before the end (it says why above). Do what it says, then paste the same command again.'
        Set-Content -Encoding UTF8 $report $seen
        return
    }
    D info *> $null
    Check 'OpenHerd''s Docker in WSL runs' ($LASTEXITCODE -eq 0)
    Note "Docker: $(D info --format '{{.ServerVersion}}, {{.NCPU}} CPUs, {{.MemTotal}} bytes, cgroup v{{.CgroupVersion}}, {{.Driver}}' 2>&1 | Text)"

    Note '--- The box'
    # Through the installer, as the command on a project's page runs it.
    $began = Get-Date
    Watch-Window 'the box was built' { & $installer up --agent claude --site https://registry.npmjs.org }
    $running = D inspect -f '{{.State.Running}}' openherd-box 2>&1 | Text
    Check "openherd up: the box built and the gate started, in $([int]((Get-Date) - $began).TotalSeconds) s" ($running -eq 'true') $running
    Note "Claude Code: $(D exec -u agent openherd-box claude --version 2>&1 | Text)"
    Note (D inspect -f 'box: {{.HostConfig.NanoCpus}} nano-CPUs, {{.HostConfig.Memory}} bytes, pids {{.HostConfig.PidsLimit}}, caps dropped {{.HostConfig.CapDrop}}' openherd-box 2>&1 | Text)
    In-Linux test -c /dev/dxg
    if ($LASTEXITCODE -eq 0) {
        $drivers = D exec -u agent openherd-box sh -c 'test -r /dev/dxg && ldconfig -p | grep -c libdxcore.so' 2>&1 | Text
        Check 'the box has this computer''s graphics card, and finds its drivers' ($drivers -match '^[1-9]') $drivers
        Note "Its name, if it's NVIDIA's: $(D exec -u agent openherd-box nvidia-smi '--query-gpu=name' '--format=csv,noheader' 2>&1 | Text)"
    }
    else { Note '(to know) WSL has no graphics card here, so the box having it isn''t checked.' }

    Note '--- What OpenHerd''s Linux sees'
    # What's mounted, not what's in /mnt: WSL leaves an empty /mnt/c from this Linux's first start,
    # before its settings hold.
    $mounts = @(In-Linux cat /proc/mounts 2>$null | ForEach-Object { ($_ -split ' ')[1] })
    $drives = @($mounts | Where-Object { $_ -match '^/mnt/' -and $_ -notmatch '^/mnt/(openherd-state|wslg?)(/|$)' })
    Check 'none of this computer''s drives is open to it' ($mounts.Count -gt 0 -and $drives.Count -eq 0) ($drives -join ', ')
    $shared = In-Linux ls /mnt/openherd-state 2>&1 | Text
    Check 'the state folder, shared' ($shared -match 'policy\.json') $shared
    Check 'the gate wrote its certificate to the state folder' (Test-Path (Join-Path $HOME '.openherd\state\gate.pem'))
    # A Windows program, tried for real: WSL tells every Linux what to start one with, also a Linux
    # that isn't let to.
    $program = Join-Path $HOME '.openherd\state\windows-check.exe'
    Copy-Item $oh $program
    $there = '/mnt/openherd-state/windows-check.exe'
    In-Linux test -x $there *> $null
    $runnable = $LASTEXITCODE -eq 0
    $ran = In-Linux $there --version 2>&1 | Text
    Check 'it can''t start a Windows program' ($runnable -and $LASTEXITCODE -ne 0 -and $ran -notmatch '^openherd \d') "there: $runnable, it said: $ran"
    D cp $there openherd-box:/tmp/windows-check.exe *> $null
    $copied = $LASTEXITCODE -eq 0
    foreach ($who in 'agent', 'root') {
        $ran = D exec -u $who openherd-box /tmp/windows-check.exe --version 2>&1 | Text
        Check "nor can $who in the box" ($copied -and $LASTEXITCODE -ne 0 -and $ran -notmatch '^openherd \d') "copied: $copied, it said: $ran"
    }
    D exec -u root openherd-box rm -f /tmp/windows-check.exe *> $null
    Remove-Item $program
    $mounted = D exec -u root openherd-box mount -t tmpfs none /mnt 2>&1 | Text
    Check 'root in the box can''t mount anything' ($LASTEXITCODE -ne 0) $mounted
    In-Linux sh -c 'mkdir -p /tmp/c && mount -t drvfs C: /tmp/c && umount /tmp/c' *> $null
    Note "(to know) root in OpenHerd's Linux, outside the box, can mount C: itself: $($LASTEXITCODE -eq 0)"

    Note '--- The gate lets the box reach the internet, and nothing else'
    Expect 'a website, through the gate' '200' https://example.com
    Expect 'a package registry, through the gate' '200' https://registry.npmjs.org/left-pad
    Expect 'around the gate, there''s no route' '000' --noproxy '*' -m 6 https://example.com
    Expect 'this computer, by Docker''s address for it' '403' http://172.17.0.1/
    Expect 'localhost, through the gate' '403' --noproxy nothing.invalid http://localhost:8080/
    Expect 'a private address' '403' http://10.0.0.1/
    Expect 'the cloud''s metadata' '403' http://169.254.169.254/metadata/instance
    Expect 'a local name' '403' http://host.docker.internal/
    # Read whole, then picked from: cutting a pipe short kills wsl.exe, and the console keeps its modes.
    $routes = @(In-Linux /sbin/ip route 2>&1)
    $route = $routes | Where-Object { $_ -match '^default' } | Select-Object -First 1
    $windows = ([string]$route -split '\s+')[2]
    if ($windows) { Expect "Windows, by WSL's address for it, $windows" '403' "http://$windows/" }
    else { Note "(to know) That Linux names no address for Windows, so it isn't tried. Its routes: $($routes | Text)" }
    $lan = Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue |
        Where-Object { $_.IPAddress -notmatch '^(127\.|169\.254\.|172\.)' } | Select-Object -First 1
    if ($lan) { Expect "Windows, by its own address, $($lan.IPAddress)" '403' "http://$($lan.IPAddress)/" }

    Note '--- Terminals, and staying up'
    # As the window shows an agent's: keys go in and the screen comes out through plain pipes.
    D exec -u agent openherd-box tmux new-session -d -s window-check sh *> $null
    $start = New-Object System.Diagnostics.ProcessStartInfo 'wsl.exe', '-d OpenHerd -u root --exec docker exec -i -u agent openherd-box /usr/local/bin/openherd box screen window-check 80 24'
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $encoding = [Console]::InputEncoding
    [Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false # nothing of its own first
    $screen = [System.Diagnostics.Process]::Start($start)
    [Console]::InputEncoding = $encoding
    $keys = $screen.StandardInput.BaseStream
    # A frame (crates/runner/src/frames.rs): k, how many bytes follow, and those.
    $typed = [System.Text.Encoding]::UTF8.GetBytes("echo $([char]0xE9)-`$((40+2))`r")
    $frame = [byte[]](@([byte][char]'k', 0, 0, 0, $typed.Length) + $typed)
    $buffer = New-Object byte[] 65536
    $shown = ''
    $began = Get-Date
    $keys.Write($frame, 0, $frame.Length)
    $keys.Flush()
    while (-not $shown.Contains("$([char]0xE9)-42") -and ((Get-Date) - $began).TotalSeconds -lt 15) {
        $read = $screen.StandardOutput.BaseStream.ReadAsync($buffer, 0, $buffer.Length)
        if (-not $read.Wait(15000) -or $read.Result -eq 0) { break }
        $shown += [System.Text.Encoding]::UTF8.GetString($buffer, 0, $read.Result)
    }
    Check "a terminal in the box shows here and hears keys, in $([int]((Get-Date) - $began).TotalMilliseconds) ms" ($shown.Contains("$([char]0xE9)-42")) $shown
    $keys.Close()
    Check 'and what shows it ends with the window' ($screen.WaitForExit(15000))
    $clients = D exec -u agent openherd-box tmux list-clients 2>&1 | Text
    $pane = D exec -u agent openherd-box tmux capture-pane -p -t window-check 2>&1 | Text
    Check 'and leaves nothing in the box, nor types anything' ($clients -eq '' -and $pane -match '-42\s+\$$') "$clients, $pane"
    D exec -u agent openherd-box tmux kill-session -t window-check *> $null
    $started = D inspect -f '{{.State.StartedAt}}' openherd-box 2>&1 | Text
    Note 'Waiting 60 s with nothing of this check open in WSL (WSL stops a Linux idle for 15 s)…'
    Start-Sleep -Seconds 60
    $now = D inspect -f '{{.State.StartedAt}} {{.State.Running}}' openherd-box 2>&1 | Text
    Check 'the box runs on, the same, with nothing open in WSL' ($now -eq "$started true") "$started, then $now"
    wsl.exe --terminate OpenHerd *> $null
    $began = Get-Date
    Watch-Window 'Docker started again' { & $oh up --agent claude --site https://registry.npmjs.org }
    $running = D inspect -f '{{.State.Running}}' openherd-box 2>&1 | Text
    Check "with WSL's Linux stopped, openherd starts its Docker and the box again, in $([int]((Get-Date) - $began).TotalSeconds) s" ($running -eq 'true') $running
    # And read by another program, which waits until nothing holds what openherd writes to.
    wsl.exe --terminate OpenHerd *> $null
    $start = New-Object System.Diagnostics.ProcessStartInfo $oh, 'up --agent claude --site https://registry.npmjs.org'
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $began = Get-Date
    $ended = [System.Diagnostics.Process]::Start($start).StandardOutput.ReadToEndAsync().Wait(180000)
    Check "what openherd writes ends when it does, though the Docker it started runs on, after $([int]((Get-Date) - $began).TotalSeconds) s" $ended

    Note '--- Updates'
    $status = & $oh status 2>&1 | Text
    Check 'OpenHerd updates itself (openherd status says nothing of updates being off)' ($status -notmatch 'updates are off') $status
    $source = Get-Content (Join-Path $HOME '.openherd\runner\source') -ErrorAction SilentlyContinue | Text
    $site = if ($env:OPENHERD_SITE) { $env:OPENHERD_SITE } else { 'https://openherd.ai' }
    $want = if ($env:OPENHERD_RUN_SOURCE) { $env:OPENHERD_RUN_SOURCE } else { "$site/run" }
    Check "updates come from where it was installed from, $want" ($source -eq $want) $source
    # The watcher is a thread of each agent's listener: the one that watches holds this lock.
    $alive = @(Get-ChildItem (Join-Path $HOME '.openherd\state\agents\*.alive') -ErrorAction SilentlyContinue |
        Where-Object { $_.LastWriteTime -gt (Get-Date).AddSeconds(-20) })
    if ($alive.Count -gt 0) {
        $watched = $false
        try {
            $lock = [IO.File]::Open((Join-Path $HOME '.openherd\state\update-watch.lock'), 'Open', 'ReadWrite', 'ReadWrite')
            try { $lock.Lock(0, 1); $lock.Unlock(0, 1) } catch { $watched = $true } finally { $lock.Close() }
        } catch { }
        Check "a listener watches for updates ($($alive.Count) listening)" $watched
    } else {
        Note '(to know) No agent runs here, so the update watcher, in each agent''s listener, isn''t checked.'
    }

    Note '--- openherd doctor'
    Note (& $oh doctor 2>&1 | Text)

    Note '--- openherd uninstall'
    # What's the person's own: their PATH as it's written, their Linuxes in WSL, and what they have
    # in a Docker of their own (Docker Desktop), if it runs.
    function Mine {
        $path = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $linuxes = Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Lxss' -ErrorAction SilentlyContinue |
            ForEach-Object { $_.GetValue('DistributionName') }
        $docker = if (Get-Command docker -ErrorAction SilentlyContinue) {
            docker ps -a -q --no-trunc 2>$null; docker volume ls -q 2>$null; docker network ls -q 2>$null; docker image ls -a -q 2>$null
        }
        @{
            Path = @([string]$path -split ';' | Where-Object { $_ -ne (Split-Path $oh) }) -join ';'
            Linuxes = @($linuxes | Where-Object { $_ -ne 'OpenHerd' } | Sort-Object) -join ', '
            Docker = @($docker | Sort-Object) -join ' '
            Ours = @($linuxes) -contains 'OpenHerd'
        }
    }
    $before = Mine
    $uninstall = @('uninstall')
    if ($env:OPENHERD_CHECK_REMOVE -eq '1') { $uninstall += '--yes' }
    else { Write-Host "It shows what goes and what stays, and asks. Say y to check that too: it removes the OpenHerd that this check set up." }
    # In this console, as a person runs it.
    $done = Start-Process -FilePath $oh -ArgumentList $uninstall -NoNewWindow -Wait -PassThru
    if (Test-Path $oh) {
        Note "OpenHerd is still here (exit $($done.ExitCode)): nothing about removing it was checked."
    } else {
        Check 'openherd uninstall says it went well' ($done.ExitCode -eq 0) "exit $($done.ExitCode)"
        $after = Mine
        $left = Get-ChildItem -Force (Join-Path $HOME '.openherd') -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name
        Check 'its folder is gone' (-not (Test-Path (Join-Path $HOME '.openherd'))) ($left -join ', ')
        Check 'its Linux is gone from WSL' (-not $after.Ours)
        Check "your other Linuxes are as they were ($(if ($before.Linuxes) { $before.Linuxes } else { 'none' }))" ($after.Linuxes -eq $before.Linuxes) $after.Linuxes
        Check 'your PATH is as it was without it' ($after.Path -ceq $before.Path)
        if ($before.Docker) { Check 'what''s in Docker Desktop is as it was' ($after.Docker -eq $before.Docker) }
        $engine = @(Get-CimInstance Win32_Process -Filter "Name = 'wsl.exe'" | Where-Object { $_.CommandLine -match 'openherd-engine' })
        Check 'nothing that ran its Docker is left running' ($engine.Count -eq 0)
        # Its program, moved out of the folder, goes once it has ended.
        $moved = { Get-ChildItem -Force $env:TEMP, $HOME -Filter '.openherd.*' -ErrorAction SilentlyContinue }
        for ($i = 0; (& $moved) -and $i -lt 10; $i++) { Start-Sleep 1 }
        Check 'its program left nothing behind' (-not (& $moved)) "$(& $moved)"
    }

    Note "--- $($count.fail) failed"
    Set-Content -Encoding UTF8 $report $seen
    Write-Host "All of it is in $report"
}

# What openherd writes is UTF-8; this console reads it so while the check runs.
& {
    $was = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
        Test-OpenHerdOnWindows
    } finally {
        [Console]::OutputEncoding = $was
    }
}
