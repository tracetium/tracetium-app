# R0 install test (Windows, NSIS): silent install into a temp folder → launch the INSTALLED exe (real window, --smoke)
# → check the report → silent uninstall. Usage: install_test.ps1 -Installer <Tracetium_*-setup.exe> -Out <dir>
# Q-333 (CI, desktop.yml): -Shard k -Shards n runs only shard k of the ui-script steps (whole groups of
# install_step_groups.py, serial in this one process) - no other check, no summary - and writes shard_<k>.json;
# -MergeShards <dir> copies the shard folders under <dir> into -Out, fails when a step did not run exactly once, and runs
# everything else of the test (smoke, checks, summary) on the merged outputs. Without these options: the serial test.
param([Parameter(Mandatory=$true)][string]$Installer, [string]$Out = "install-test-out", [int]$Shard = -1, [int]$Shards = 0, [string]$MergeShards = "")
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot 'install_shards.ps1')
$shardRun = $Shards -gt 0
$mergeRun = $MergeShards -ne ""
if ($shardRun -and (($Shard -lt 0) -or ($Shard -ge $Shards) -or $mergeRun)) { throw "-Shard k -Shards n needs 0 <= k < n and no -MergeShards" }
if ((-not $shardRun) -and ($Shard -ge 0)) { throw "-Shard needs -Shards" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$script:mergedFocus = @()
# the out folder(s) the ui-script steps wrote to: absolute paths an app run stored name these (another machine's in a merge)
$script:stepOuts = @($Out)
if ($mergeRun) {
  if (@(Get-ChildItem -Force -Path $Out).Count -gt 0) { throw "-MergeShards needs an empty -Out folder ($Out is not empty)" }
  $mergeDef = Get-Content (Join-Path $PSScriptRoot 'install_steps.json') -Raw | ConvertFrom-Json
  $merge = Merge-InstallShards $MergeShards $Out $mergeDef.steps (Get-ShardIdentity $Installer)
  foreach ($sh in $merge.shards) { Write-Host "shard $($sh.shard) on $($sh.machine): $($sh.steps) steps in $($sh.seconds) s, finished $($sh.complete)" }
  if ($merge.problems.Count -gt 0) {
    foreach ($mp in $merge.problems) {
      Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} FAILED merge: {1}" -f (Get-Date -Format o), $mp)
      Write-Host "::error title=installed-app test shards::$mp"
    }
    throw "the shards of the installed-app test are not complete: $($merge.problems.Count) problem(s), first: $($merge.problems[0])"
  }
  $script:mergedFocus = @($merge.focus)
  $script:stepOuts = @($merge.outs)
  Write-Host "shards merged: every Windows step of install_steps.json ran exactly once"
}
$dest = Join-Path $env:RUNNER_TEMP "tracetium-install-test"
if (-not $env:RUNNER_TEMP) { $dest = Join-Path $env:TEMP "tracetium-install-test" }
# Q-360: the self-hosted Windows runner runs this test on the user's own account, and the per-user installer writes
# the same registry keys and shortcuts as the owner's real installation (Uninstall\Tracetium with InstallLocation,
# Software\<publisher>\Tracetium = the folder the next update installs into, the Open-with and tracetium:// classes,
# Desktop and Start menu Tracetium.lnk, Documents\Tracetium Examples). The silent install pointed them at $dest and the
# silent uninstall deleted them, so after a CI run the owner's install had no shortcuts and its next update went to
# the runner's temp folder. Everything is saved before the installer runs and put back in the finally block at the end
# (also after a failure); owner_install_kept in install_test.json compares the state before and after. The backup
# lives outside $Out (never uploaded with the test output) and is marked pending, so a run that was killed before its
# finally block is restored by the next run before it takes a new backup.
# OWNER-STATE-BEGIN
$script:ownerBackup = Join-Path $env:LOCALAPPDATA "tracetium-install-test-owner-backup"
$script:ownerRestored = $false
function Get-OwnerItems {
  $keys = @("Software\Microsoft\Windows\CurrentVersion\Uninstall\Tracetium", "Software\Tracetium Project\Tracetium", "Software\Classes\tracetium")
  foreach ($x in @("PrjPcb", "SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib")) { $keys += "Software\Classes\Tracetium.$x" }
  $items = @()
  $i = 0
  foreach ($k in $keys) { $items += [pscustomobject]@{ kind = "key"; label = "HKCU\$k"; path = "HKCU:\$k"; name = ""; id = "k$i" }; $i++ }
  foreach ($x in @("PrjPcb", "SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib")) {
    $items += [pscustomobject]@{ kind = "value"; label = "HKCU\Software\Classes\.$x\OpenWithProgids\Tracetium.$x"; path = "HKCU:\Software\Classes\.$x\OpenWithProgids"; name = "Tracetium.$x"; id = "v$i" }; $i++
  }
  $items += [pscustomobject]@{ kind = "file"; label = "Desktop\Tracetium.lnk"; path = (Join-Path ([Environment]::GetFolderPath("Desktop")) "Tracetium.lnk"); name = ""; id = "f$i" }; $i++
  $items += [pscustomobject]@{ kind = "file"; label = "Start menu\Tracetium\Tracetium.lnk"; path = (Join-Path ([Environment]::GetFolderPath("Programs")) "Tracetium\Tracetium.lnk"); name = ""; id = "f$i" }; $i++
  $items += [pscustomobject]@{ kind = "dir"; label = "Documents\Tracetium Examples"; path = (Join-Path ([Environment]::GetFolderPath("MyDocuments")) "Tracetium Examples"); name = ""; id = "d$i" }
  return $items
}
function Invoke-Reg([string[]]$ArgList) {
  # reg.exe writes its success message to stderr - run it as its own process so PowerShell 5.1 never turns that into an error
  $log = Join-Path $script:ownerBackup "reg.log"
  $rp = Start-Process -FilePath "reg.exe" -ArgumentList $ArgList -Wait -PassThru -NoNewWindow -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
  return $rp.ExitCode
}
function Get-RegTreeText([string]$path) {
  if (-not (Test-Path -LiteralPath $path)) { return "<none>" }
  $all = @(Get-Item -LiteralPath $path) + @(Get-ChildItem -LiteralPath $path -Recurse -ErrorAction SilentlyContinue)
  $lines = @()
  foreach ($k in ($all | Sort-Object Name)) {
    $lines += "[" + $k.Name.Substring($all[0].Name.Length) + "]"
    foreach ($n in (@($k.GetValueNames()) | Sort-Object)) {
      $lines += "$n=$($k.GetValueKind($n)):$((@($k.GetValue($n, $null, 'DoNotExpandEnvironmentNames')) | ForEach-Object { "$_" }) -join '|')"
    }
  }
  return $lines -join "`n"
}
function Get-OwnerItemState($it) {
  switch ($it.kind) {
    "key" { return Get-RegTreeText $it.path }
    "value" {
      if (-not (Test-Path -LiteralPath $it.path)) { return "<none>" }
      $k = Get-Item -LiteralPath $it.path
      if (@($k.GetValueNames()) -notcontains $it.name) { return "<none>" }
      return "$($k.GetValueKind($it.name)):$($k.GetValue($it.name, $null, 'DoNotExpandEnvironmentNames'))"
    }
    "file" { if (Test-Path -LiteralPath $it.path -PathType Leaf) { return (Get-FileHash -LiteralPath $it.path).Hash } return "<none>" }
    "dir" {
      if (-not (Test-Path -LiteralPath $it.path -PathType Container)) { return "<none>" }
      $base = (Get-Item -LiteralPath $it.path).FullName
      return (@(Get-ChildItem -LiteralPath $base -Recurse -File | Sort-Object FullName | ForEach-Object { "$($_.FullName.Substring($base.Length))=$((Get-FileHash -LiteralPath $_.FullName).Hash)" }) -join ";")
    }
  }
}
function Get-OwnerInstallState {
  $st = [ordered]@{}
  foreach ($it in Get-OwnerItems) { $st[$it.label] = Get-OwnerItemState $it }
  return $st
}
function Save-OwnerInstall {
  New-Item -ItemType Directory -Force -Path $script:ownerBackup | Out-Null
  Get-ChildItem -LiteralPath $script:ownerBackup -Force | Remove-Item -Recurse -Force  # the previous run's backup (already restored)
  $saved = [ordered]@{}
  foreach ($it in Get-OwnerItems) {
    $b = Join-Path $script:ownerBackup $it.id
    $state = Get-OwnerItemState $it
    $saved[$it.id] = ($state -ne "<none>")
    if ($state -eq "<none>") { continue }
    switch ($it.kind) {
      "key" {
        $rc = Invoke-Reg @("export", "`"$($it.path -replace '^HKCU:', 'HKCU')`"", "`"$b.reg`"", "/y")
        if ($rc -ne 0) { throw "Q-360: reg export of $($it.label) failed (exit $rc) - the owner's install could not be saved" }
      }
      "value" {
        $k = Get-Item -LiteralPath $it.path
        [ordered]@{ kind = "$($k.GetValueKind($it.name))"; data = "$($k.GetValue($it.name, $null, 'DoNotExpandEnvironmentNames'))" } | ConvertTo-Json | Set-Content -LiteralPath "$b.json" -Encoding UTF8
      }
      "file" { Copy-Item -LiteralPath $it.path -Destination "$b.file" -Force }
      "dir" { Copy-Item -LiteralPath $it.path -Destination "$b.dir" -Recurse -Force }
    }
  }
  $saved | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $script:ownerBackup "saved.json") -Encoding UTF8
  Set-Content -LiteralPath (Join-Path $script:ownerBackup "PENDING") -Value "saved $((Get-Date).ToUniversalTime().ToString('o'))" -Encoding ASCII
}
function Restore-OwnerInstall {
  $pending = Join-Path $script:ownerBackup "PENDING"
  if ($script:ownerRestored -or -not (Test-Path -LiteralPath $pending)) { return }
  $saved = Get-Content -LiteralPath (Join-Path $script:ownerBackup "saved.json") -Raw | ConvertFrom-Json
  $moved = Join-Path $script:ownerBackup "left-by-test"  # what the test left where the owner had nothing (moved, not deleted)
  foreach ($it in Get-OwnerItems) {
    $b = Join-Path $script:ownerBackup $it.id
    $had = [bool]$saved.($it.id)
    switch ($it.kind) {
      "key" {
        if (Test-Path -LiteralPath $it.path) { Remove-Item -LiteralPath $it.path -Recurse -Force }
        if ($had) {
          $rc = Invoke-Reg @("import", "`"$b.reg`"")
          if ($rc -ne 0) { Write-Host "::error title=owner install not restored::reg import of $($it.label) failed (exit $rc), backup $b.reg" }
        }
      }
      "value" {
        if ($had) {
          $v = Get-Content -LiteralPath "$b.json" -Raw | ConvertFrom-Json
          if (-not (Test-Path -LiteralPath $it.path)) { New-Item -Path $it.path -Force | Out-Null }
          New-ItemProperty -LiteralPath $it.path -Name $it.name -Value $v.data -PropertyType $v.kind -Force | Out-Null
        } elseif (Test-Path -LiteralPath $it.path) {
          Remove-ItemProperty -LiteralPath $it.path -Name $it.name -ErrorAction SilentlyContinue
        }
      }
      { $_ -in @("file", "dir") } {
        if (Test-Path -LiteralPath $it.path) {
          New-Item -ItemType Directory -Force -Path $moved | Out-Null
          Move-Item -LiteralPath $it.path -Destination (Join-Path $moved "$($it.id)-$([DateTime]::UtcNow.Ticks)") -Force
        }
        if ($had) {
          New-Item -ItemType Directory -Force -Path (Split-Path -Parent $it.path) | Out-Null
          Copy-Item -LiteralPath "$b.$($it.kind)" -Destination $it.path -Recurse -Force
        }
      }
    }
  }
  Set-Content -LiteralPath $pending -Value "restored $((Get-Date).ToUniversalTime().ToString('o'))" -Encoding ASCII
  Rename-Item -LiteralPath $pending -NewName "RESTORED" -Force -ErrorAction SilentlyContinue
  if (Test-Path -LiteralPath (Join-Path $script:ownerBackup "RESTORED")) { $script:ownerRestored = $true }
}
# OWNER-STATE-END
Restore-OwnerInstall  # a previous run that was killed before its finally block
$script:ownerRestored = $false
$ownerBefore = Get-OwnerInstallState
Save-OwnerInstall
try {
$size = (Get-Item $Installer).Length
# BRAND.md §7 installer options: /OPENWITH (Open-with entries, never the default program) and /EXAMPLE (example
# project in Documents) – /D=… must stay the last argument
# Q-132 upgrade from the previous product name: a stand-in uninstall entry under that name (only when no real one exists
# on this machine) must be found by the installer and its uninstaller run (/REMOVEOLD = remove it in a silent install).
$oldName = "Esencium" # legacy name, migration only
$oldKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$oldName"
$oldReal = (Test-Path $oldKey) -or (Test-Path "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$oldName")
$oldMark = Join-Path $Out "old_name_uninstalled.txt"
$oldCmd = Join-Path $Out "old_name_uninstall.cmd"
Remove-Item -Force -ErrorAction SilentlyContinue $oldMark
if (-not $oldReal) {
  Set-Content -Path $oldCmd -Value "@echo off`r`necho removed %*> `"$oldMark`"" -Encoding ASCII
  New-Item -Path $oldKey -Force | Out-Null
  New-ItemProperty -Path $oldKey -Name "UninstallString" -Value "cmd.exe /c `"$oldCmd`"" -PropertyType String -Force | Out-Null
}
# Q-141: run 43738111115 hung here - the silent install started the app (the installer read "/R" = run after install out
# of "/REMOVEOLD") and `Start-Process -Wait` waited for that child window until the owner closed it. Every installer
# call now waits only for the installer's own process, with a time limit ($env:INSTALLER_TIMEOUT s, default 300), and
# afterwards no process of the installed folder may be running (a silent install / uninstall never starts the app).
$script:installerTimeout = 300; if ($env:INSTALLER_TIMEOUT) { $script:installerTimeout = [int]$env:INSTALLER_TIMEOUT }
function Test-InstalledPath($proc) {
  # Path can be unreadable for processes of other users / elevated ones - such a process is never ours
  try { $path = $proc.Path } catch { return $false }
  return [bool]($path -and $path.StartsWith($dest, [StringComparison]::OrdinalIgnoreCase))
}
function Get-InstalledAppPids { return ,@(Get-Process -ErrorAction SilentlyContinue | Where-Object { Test-InstalledPath $_ } | ForEach-Object { $_.Id }) }
function Stop-InstalledApp([string]$label, $before) {
  # processes of the installed folder that were not running before the installer call
  $started = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { (Test-InstalledPath $_) -and (@($before) -notcontains $_.Id) })
  foreach ($q in $started) { Stop-Process -Id $q.Id -Force -ErrorAction SilentlyContinue }
  if ($started.Count -gt 0) {
    $msg = "$label started the app ($(($started | ForEach-Object { "$($_.ProcessName) pid $($_.Id)" }) -join ', ')) - a silent installer call must never start it"
    Write-Host "::error title=installer started the app::$msg"
    throw $msg
  }
}
function Invoke-Installer([string]$File, [string[]]$ArgList, [string]$label) {
  $script:appBefore = Get-InstalledAppPids
  $ip = Start-Process -FilePath $File -ArgumentList $ArgList -PassThru
  $null = $ip.Handle  # keeps ExitCode readable after the process ends
  if (-not $ip.WaitForExit($script:installerTimeout * 1000)) {
    Stop-Process -Id $ip.Id -Force -ErrorAction SilentlyContinue
    Stop-InstalledApp $label $script:appBefore
    $msg = "$label did not finish within $($script:installerTimeout) s ($File $($ArgList -join ' '))"
    Write-Host "::error title=$label timed out::$msg"
    throw $msg
  }
  Start-Sleep -Seconds 2  # an app started by the installer's last instruction needs a moment to appear
  Stop-InstalledApp $label $script:appBefore
  Write-Host "${label}: exit code $($ip.ExitCode), no app process started"
  return $ip
}
function Invoke-Uninstall {
  $uninst = Get-ChildItem -Path $dest -Filter "uninstall*.exe" | Select-Object -First 1
  if ($uninst) {
    $null = Invoke-Installer $uninst.FullName @("/S") "silent uninstall"
    # the NSIS uninstaller copies itself to %TEMP% and runs that copy, so its first process ends at once (the old
    # `Start-Process -Wait` waited for the copy as a child) - wait, with the same limit, until the installed exe is gone
    $uw = [Diagnostics.Stopwatch]::StartNew()
    while ((Test-Path $exe.FullName) -and ($uw.Elapsed.TotalSeconds -lt $script:installerTimeout)) { Start-Sleep -Milliseconds 500 }
    Start-Sleep -Seconds 3
    Stop-InstalledApp "silent uninstall" $script:appBefore
  }
}
$p = Invoke-Installer $Installer @("/S", "/OPENWITH", "/EXAMPLE", "/REMOVEOLD", "/D=$dest") "silent install"
if (-not $oldReal) { Remove-Item -Path $oldKey -Recurse -Force -ErrorAction SilentlyContinue }
$oldUpgrade = if ($oldReal) { "skipped: a real installation under the previous name exists" } elseif (Test-Path $oldMark) { "ok: $((Get-Content $oldMark -Raw).Trim())" } else { "FAILED: the previous name's uninstaller was not run" }
Write-Host "previous-name upgrade: $oldUpgrade"
if ($p.ExitCode -ne 0) { throw "installer exit code $($p.ExitCode)" }
if ($oldUpgrade -like "FAILED*") { throw "previous-name upgrade: $oldUpgrade" }
$owExts = @("PrjPcb", "SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib")
function Get-OpenWith {
  $found = @()
  foreach ($x in $owExts) {
    foreach ($root in @("HKCU:", "HKLM:")) {
      $k = "$root\Software\Classes\.$x\OpenWithProgids"
      if ((Test-Path $k) -and (@((Get-Item $k).Property) -contains "Tracetium.$x")) { $found += "$root$x" }
    }
  }
  return ,$found
}
function Get-DefaultTouched {
  $t = @()
  foreach ($x in $owExts) {
    foreach ($root in @("HKCU:", "HKLM:")) {
      $d = (Get-ItemProperty -Path "$root\Software\Classes\.$x" -Name "(default)" -ErrorAction SilentlyContinue)."(default)"
      if ($d -like "Tracetium*") { $t += "$root$x" }
    }
  }
  return ,$t
}
$owInstalled = Get-OpenWith
$owDefault = Get-DefaultTouched
$examplePrj = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "Tracetium Examples\Demo\Demo.PrjPcb"
$exampleOk = Test-Path $examplePrj
# QUEUE Q-112: the installer registers the tracetium:// scheme (Software\Classes\tracetium, open command = tracetium.exe "%1")
$deepLinkOk = $false
foreach ($root in @("HKCU:", "HKLM:")) {
  $cmd = (Get-ItemProperty -Path "$root\Software\Classes\tracetium\shell\open\command" -Name "(default)" -ErrorAction SilentlyContinue)."(default)"
  if ($cmd -like "*tracetium.exe*%1*") { $deepLinkOk = $true }
}
$exe = Get-ChildItem -Path $dest -Filter "tracetium.exe" -Recurse | Select-Object -First 1
if (-not $exe) { throw "tracetium.exe not found under $dest" }
# Every step of the installed exe is logged (2026-11-02: the CI run died after the first smoke with no clue):
# install-test-out/steps.log gets one line per call (time, step, exit code), each call's stdout / stderr go to
# install-test-out/logs/<n>_<step>.{out,err}.log, and a missing report throws a sentence naming the file, the step,
# its exit code and the stderr tail (a Rust panic message lands there).
$script:stepNo = 0
$script:lastStep = ""
# Q-139 / D-069: the steps run while the owner works on this machine; no test window may become the foreground window.
# Every app call is watched every 250 ms: a foreground window that belongs to the app's process is recorded here (the
# nofocus check below fails on any).
$script:focusSteals = @($script:mergedFocus)  # Q-333: focus taken during the steps of the shards (shard_<k>.json)
Add-Type -Namespace TrFocus -Name Fg -MemberDefinition @"
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
"@
function Watch-Focus($proc, [string]$label, [int]$limitMs) {
  # returns $false when the process is still running after $limitMs (0 = no limit)
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while (-not $proc.WaitForExit(250)) {
    $fgPid = [uint32]0
    $null = [TrFocus.Fg]::GetWindowThreadProcessId([TrFocus.Fg]::GetForegroundWindow(), [ref]$fgPid)
    if (($fgPid -eq $proc.Id) -and ($script:focusSteals -notcontains $label)) {
      $script:focusSteals += $label
      Write-Host "::warning title=test window took the focus::$label"
    }
    if (($limitMs -gt 0) -and ($sw.ElapsedMilliseconds -gt $limitMs)) { return $false }
  }
  return $true
}
$script:uiTimeout = 120; if ($env:UI_STEP_TIMEOUT) { $script:uiTimeout = [int]$env:UI_STEP_TIMEOUT }
$script:appTimeout = 600; if ($env:APP_STEP_TIMEOUT) { $script:appTimeout = [int]$env:APP_STEP_TIMEOUT }
function Invoke-App([string[]]$ArgList) {
  $script:stepNo++
  $name = ($ArgList | Select-Object -First 2) -join "_" -replace '[^A-Za-z0-9_-]', ''
  $logs = Join-Path $Out "logs"
  New-Item -ItemType Directory -Force -Path $logs | Out-Null
  $o = Join-Path $logs ("{0:d2}_{1}.out.log" -f $script:stepNo, $name)
  $e = Join-Path $logs ("{0:d2}_{1}.err.log" -f $script:stepNo, $name)
  if ($ArgList[0] -eq "--ui-script") {
    # Q-001 (audit 2026-11-10 #2): every --ui-script step gets a 120 s timeout ($env:UI_STEP_TIMEOUT overrides it, e.g.
    # to prove this guard); a hung step fails the test at once and names the ui-script instead of blocking the runner.
    $p = Start-Process -FilePath $exe.FullName -ArgumentList $ArgList -PassThru -RedirectStandardOutput $o -RedirectStandardError $e
    $null = $p.Handle  # keeps ExitCode readable after the process ends
    if (-not (Watch-Focus $p $name ($script:uiTimeout * 1000))) {
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
      $msg = "ui-script step '$($ArgList[1])' timed out after $($script:uiTimeout) s (step $($script:stepNo), stderr $e)"
      Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} FAILED {1}" -f (Get-Date -Format o), $msg)
      Write-Host "::error title=ui-script $($ArgList[1]) timed out::$msg"
      throw $msg
    }
    $p.WaitForExit()
  } else {
    # CI fix (desktop 45967625030 on b45a704): the --smoke step smoke_open_quoted did not end for 40 min and the whole
    # step hit the job's 45-min limit with no FAILED line and the app left running. Every other app step now has a time
    # limit too ($script:appTimeout, default 600 s – normal: seconds; $env:APP_STEP_TIMEOUT overrides it): a hung step
    # is ended, fails at once and names itself and its log.
    $p = Start-Process -FilePath $exe.FullName -ArgumentList $ArgList -PassThru -RedirectStandardOutput $o -RedirectStandardError $e
    $null = $p.Handle
    if (-not (Watch-Focus $p $name ($script:appTimeout * 1000))) {
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
      $msg = "app step '$($ArgList[0])' (step $($script:stepNo), tracetium $($ArgList -join ' ')) timed out after $($script:appTimeout) s, stderr $e"
      Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} FAILED {1}" -f (Get-Date -Format o), $msg)
      Write-Host "::error title=app step $($ArgList[0]) timed out::$msg"
      throw $msg
    }
    $p.WaitForExit()
  }
  $script:lastStep = "step $($script:stepNo) (tracetium $($ArgList -join ' ')) exit code $($p.ExitCode), stderr $e"
  $script:lastOut = $o; $script:lastErr = $e; $script:lastExit = $p.ExitCode
  Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} {1}" -f (Get-Date -Format o), $script:lastStep)
  return $p
}
function Read-Json([string]$Path) {
  if (-not (Test-Path $Path)) {
    $tail = ""
    $errs = Get-ChildItem -Path (Join-Path $Out "logs") -Filter "*.err.log" -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
    if ($errs) { $tail = (Get-Content $errs.FullName -Tail 20 -ErrorAction SilentlyContinue) -join " | " }
    $msg = "missing report $Path after $($script:lastStep); stderr tail: $tail"
    Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} FAILED {1}" -f (Get-Date -Format o), $msg)
    throw $msg
  }
  return (Get-Content $Path -Raw | ConvertFrom-Json)
}
# Q-333: a shard runs only its ui-script steps - the smoke runs and the checks below belong to the serial / merge run
if (-not $shardRun) {
$smoke = Join-Path $Out "smoke.json"
$sw = [Diagnostics.Stopwatch]::StartNew()
$r = Invoke-App @("--smoke", "`"$smoke`"")
$sw.Stop()
if ($r.ExitCode -ne 0) { throw "tracetium --smoke exit code $($r.ExitCode)" }
$s = Read-Json $smoke
# R1: the installed app opens the synthetic sample project and draws every sheet (no private data)
$sampleDir = Join-Path $Out "sample"
Invoke-App @("--write-sample", "`"$sampleDir`"") | Out-Null
$smokeP = Join-Path $Out "smoke_project.json"
$rp = Invoke-App @("--smoke", "`"$smokeP`"", "--open", "`"$(Join-Path $sampleDir 'Demo.PrjPcb')`"", "--smoke-edit")
$sp = Read-Json $smokeP
# Open usability (bug 2026-10-31): "Open with" / tracetium <file> with a quoted path ("Copy as path"), the project
# folder, and a missing path (readable sentence, no os error code) – same resolver as File > Open Project...
$prjPath = Join-Path $sampleDir 'Demo.PrjPcb'
$oqF = Join-Path $Out "smoke_open_quoted.json"; $ofF = Join-Path $Out "smoke_open_folder.json"; $omF = Join-Path $Out "smoke_open_missing.json"
Invoke-App @("--smoke", "`"$oqF`"", ('"\"' + $prjPath + '\""')) | Out-Null
Invoke-App @("--smoke", "`"$ofF`"", "`"$sampleDir`"") | Out-Null
Invoke-App @("--smoke", "`"$omF`"", "`"$(Join-Path $Out 'no-such-folder\X.PrjPcb')`"") | Out-Null
# Q-042 spec §7: the preview budget of the router sessions measured IN the installed binary – 600 scripted preview
# updates per session kind on the dense synthetic board, no window; the report is checked below (p95 < 16 ms each)
$rbF = Join-Path $Out "route_budget.json"
Invoke-App @("--route-budget", "`"$rbF`"") | Out-Null
# Q-304: the build machine is shared by both CI jobs and the runners' cargo (run 47770496802: skew p95 28.1 ms with p50
# 11.7 ms, 2.7 ms when idle) - a report over budget is measured ONCE more and that second report is checked; a real
# regression is over budget both times. The first report stays as route_budget.first.json.
# R20261219T1037: up to TWO re-measurements, each after a 15 s pause (desktop run 50460779559, linux-wsl: every kind
# ~2x slower than on an idle machine, skew p95 16.5 ms over the 16 ms budget); a real regression is over in all three.
foreach ($rbTry in 1, 2) {
  $rbNow = $null; try { $rbNow = Get-Content -Raw $rbF | ConvertFrom-Json } catch { }
  if ($rbNow -and $rbNow.ok -eq $true) { break }
  Write-Host "::warning title=route budget re-measured (busy build machine, Q-304)::--route-budget report over budget or missing (re-measure $rbTry of 2)"
  if ($rbTry -eq 1 -and (Test-Path $rbF)) { Move-Item -Force $rbF (Join-Path $Out "route_budget.first.json") }
  elseif (Test-Path $rbF) { Remove-Item -Force $rbF }
  Start-Sleep -Seconds 15
  Invoke-App @("--route-budget", "`"$rbF`"") | Out-Null
}
# Q-212 (Q-177 check 4): headless text-render timing (no window, no GPU) of the sample's most text-heavy sheet; the
# report names the sheet only by its alias - checked below
$tbF = Join-Path $Out "text_bench.json"
Invoke-App @("--text-bench", "`"$tbF`"", "`"$(Join-Path $sampleDir 'Demo.PrjPcb')`"", "--frames", "60") | Out-Null
# Q-225 (D-111): headless design export of the sample for an AI review (no window, no GPU): design.json + design.md +
# PNG tiles of every sheet; stdout names the counts - checked below
$edDir = Join-Path $Out "export_design"
$edP = Invoke-App @("--export-design", "`"$(Join-Path $sampleDir 'Demo.PrjPcb')`"", "`"$edDir`"")
$edExit = $edP.ExitCode; $edLog = $script:lastOut
# Q-237: the sample's board for a mechanical design program (no window): JSON file + one STEP file per board and model
$msF = Join-Path $Out "mcad.json"; $msDir = Join-Path $Out "mcad_step"
$msP = Invoke-App @("--mcad-snapshot", "`"$(Join-Path $sampleDir 'Demo.PrjPcb')`"", "--out", "`"$msF`"", "--models-dir", "`"$msDir`"")
$msExit = $msP.ExitCode; $msLog = $script:lastOut
$oq = Read-Json $oqF; $of = Read-Json $ofF; $om = Read-Json $omF
$openOk = ($oq.ok -eq $true) -and ($oq.sheets.Count -eq 3) -and ($of.ok -eq $true) -and ($of.sheets.Count -eq 3) -and ("$($om.open_error)".StartsWith("Not found:")) -and (-not "$($om.open_error)".Contains("os error"))
# CI diagnosis (desktop run 43456251764: ok=false while every ui-script passed): the first check that turns $sheetsOk
# false is named in the output and in the summary (sheets_first_false)
$script:sheetsWhy = ""
function Note-Sheets([string]$where) { if ((-not $script:sheetsOk) -and ($script:sheetsWhy -eq "")) { $script:sheetsWhy = $where; Write-Host "sheetsOk turned false at $where" } }
$sheetsOk = $sp.ok -and ($sp.sheets.Count -eq 3) -and (($sp.sheets | Where-Object { -not $_.ok }).Count -eq 0); Note-Sheets 'install_test.ps1:163 $sheetsOk = $sp.ok -and ($sp.sheets.Count -eq 3) -and (($sp.sheets | Where-Object { -not $_.ok }).Count -eq 0)'
$sheetsOk = $sheetsOk -and $openOk; Note-Sheets 'install_test.ps1:164 $sheetsOk = $sheetsOk -and $openOk'
}
# Q-005: the ui-script steps are defined ONCE in tools/install_steps.json (order, sample folders, fixtures, config
# folder; install_test.sh runs the same file). This loop runs every step not marked "linux"; the blocks below only
# check the reports and the saved files.
$stepsDef = Get-Content (Join-Path $PSScriptRoot 'install_steps.json') -Raw | ConvertFrom-Json
if (-not $env:UI_STEP_TIMEOUT) { $script:uiTimeout = [int]$stepsDef.timeout_s }
# Q-237: the Fusion add-in goes into a folder of the test, not into the one of the user
$env:TRACETIUM_AUTODESK_DIR = Join-Path $Out "autodesk"
$appDefaultTimeout = $script:uiTimeout
# Q-333: the shard of every step (whole groups); a merge run has the steps' outputs from the shards already
$stepIdx = -1; $shardRan = @(); $shardMissing = @(); $shardDone = $false; $shardSw = [Diagnostics.Stopwatch]::StartNew()
if ($shardRun) { $shardOf = Get-InstallStepShards $stepsDef.steps $Shards }
try {
foreach ($appStep in $stepsDef.steps) {
  $stepIdx++
  if ($appStep.platform -eq 'linux') { continue }
  if ($mergeRun -or ($shardRun -and ($shardOf[$stepIdx] -ne $Shard))) { continue }
  if ($shardRun) { $shardRan += [string]$appStep.script }
  # a step's own timeout_s (the M1 scenario runs longer than 120 s on the Windows build machine – desktop run
  # 43474832746); UI_STEP_TIMEOUT still overrides every step
  $script:uiTimeout = $appDefaultTimeout
  if ((-not $env:UI_STEP_TIMEOUT) -and $appStep.timeout_s) { $script:uiTimeout = [int]$appStep.timeout_s }
  foreach ($d in @($appStep.fresh)) { if ($d) { Invoke-App @("--write-sample", "`"$(Join-Path $Out $d)`"") | Out-Null } }
  if ($appStep.legacy_config_dir) { New-Item -ItemType Directory -Force -Path (Join-Path $Out $appStep.legacy_config_dir) | Out-Null }
  # a fixture may live in a subfolder of its sample (kicad_eco: the footprint library folder syn.pretty)
  foreach ($fx in @($appStep.fixtures)) { if ($fx) { $fxPath = Join-Path $Out $fx.path; New-Item -ItemType Directory -Force -Path (Split-Path -Parent $fxPath) | Out-Null; Set-Content -Path $fxPath -Encoding ASCII -Value @($fx.lines) } }
  # Q-183: byte patches of the step's sample files (find / replace hex, applied only when the find bytes occur exactly
  # once; the number of hits goes to patch_<script>.txt and the step's check reads it)
  if ($appStep.patch) {
    $patchHits = @()
    foreach ($pt in @($appStep.patch)) {
      $ptFile = Join-Path $Out $pt.path
      $ptBytes = [System.IO.File]::ReadAllBytes($ptFile)
      $ptFind = [byte[]]@(for ($i = 0; $i -lt $pt.find.Length; $i += 2) { [Convert]::ToByte($pt.find.Substring($i, 2), 16) })
      $ptRep = [byte[]]@(for ($i = 0; $i -lt $pt.replace.Length; $i += 2) { [Convert]::ToByte($pt.replace.Substring($i, 2), 16) })
      $ptAt = @()
      for ($i = 0; $i -le $ptBytes.Length - $ptFind.Length; $i++) {
        if ($ptBytes[$i] -ne $ptFind[0]) { continue }
        $ptSame = $true
        for ($j = 1; $j -lt $ptFind.Length; $j++) { if ($ptBytes[$i + $j] -ne $ptFind[$j]) { $ptSame = $false; break } }
        if ($ptSame) { $ptAt += $i }
      }
      $patchHits += $ptAt.Count
      if (($ptAt.Count -eq 1) -and ($ptFind.Length -eq $ptRep.Length)) {
        [Array]::Copy($ptRep, 0, $ptBytes, $ptAt[0], $ptRep.Length)
        [System.IO.File]::WriteAllBytes($ptFile, $ptBytes)
      }
    }
    Set-Content -Path (Join-Path $Out ("patch_" + $appStep.script + ".txt")) -Encoding ASCII -Value ($patchHits -join " ")
  }
  $appOldCfg = $env:TRACETIUM_CONFIG_DIR
  # Q-132: the previous product name's config folder of the step (taken over once at start)
  $appLegacyEnv = "ESENCIUM_CONFIG_DIR" # legacy name, migration only
  $appOldLegacy = [Environment]::GetEnvironmentVariable($appLegacyEnv)
  if ($appStep.legacy_config_dir) { [Environment]::SetEnvironmentVariable($appLegacyEnv, (Join-Path $Out $appStep.legacy_config_dir)) }
  # Q-353: a step's own Documents folder (TRACETIUM_DOCUMENTS_DIR: the app's Projects / Templates folders in $Out)
  $appOldDocs = $env:TRACETIUM_DOCUMENTS_DIR
  if ($appStep.documents_dir) {
    $appDocs = Join-Path $Out $appStep.documents_dir
    New-Item -ItemType Directory -Force -Path $appDocs | Out-Null
    $env:TRACETIUM_DOCUMENTS_DIR = $appDocs
  }
  if ($appStep.config_dir) {
    $appCfg = Join-Path $Out $appStep.config_dir
    New-Item -ItemType Directory -Force -Path $appCfg | Out-Null
    $env:TRACETIUM_CONFIG_DIR = $appCfg
  }
  $appArgs = @("--ui-script", $appStep.script, "`"$(Join-Path $Out $appStep.report)`"")
  if ($appStep.project) { $appArgs += "`"$(Join-Path (Join-Path $Out $appStep.project) 'Demo.PrjPcb')`"" }
  try { Invoke-App $appArgs | Out-Null } finally { $env:TRACETIUM_CONFIG_DIR = $appOldCfg; $env:TRACETIUM_DOCUMENTS_DIR = $appOldDocs; [Environment]::SetEnvironmentVariable($appLegacyEnv, $appOldLegacy) }
  # CI diagnosis (desktop run 44217373711: a report missing was only noticed at the end, with the LAST step's logs): a
  # ui-script that ends without its report is named right after its own step, with its exit code and its own log tails
  if (-not (Test-Path (Join-Path $Out $appStep.report))) {
    $mTail = (@(Get-Content $script:lastErr -Tail 15 -ErrorAction SilentlyContinue) + @(Get-Content $script:lastOut -Tail 15 -ErrorAction SilentlyContinue)) -join " | "
    $mMsg = "ui-script $($appStep.script) ended without its report $($appStep.report): step $($script:stepNo), exit code $($script:lastExit); log tail: $mTail"
    Add-Content -Path (Join-Path $Out "steps.log") -Value ("{0} MISSING {1}" -f (Get-Date -Format o), $mMsg)
    Write-Host "::error title=ui-script $($appStep.script) wrote no report::$mMsg"
    $shardMissing += [string]$appStep.script
  }
  if ($appStep.copy_after) {
    Copy-Item -Path (Join-Path $Out $appStep.copy_after[0]) -Destination (Join-Path $Out $appStep.copy_after[1]) -ErrorAction SilentlyContinue
  }
}
$shardDone = $true
} finally {
  if ($shardRun) {
    # Q-333: the shard's report - also when a step threw (complete = false); the merge run reads it
    $shardLeft = $false
    if ($shardDone) { Invoke-Uninstall; $shardLeft = Test-Path $exe.FullName }
    $shardRep = [ordered]@{ shard = $Shard; shards = $Shards; out = $Out; empty_dirs = @(Get-EmptyDirs $Out); file_times = @(Get-FileTimes $Out); machine = $env:COMPUTERNAME; complete = $shardDone; seconds = [int]$shardSw.Elapsed.TotalSeconds;
      steps = @($shardRan); missing = @($shardMissing); focus_steals = @($script:focusSteals); uninstalled = ($shardDone -and -not $shardLeft); last_step = $script:lastStep }
    $shardId = Get-ShardIdentity $Installer
    foreach ($id in @($shardId.get_Keys())) { $shardRep[$id] = $shardId[$id] }
    $shardRep | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $Out "shard_$Shard.json")
    Write-Host "shard $Shard of ${Shards}: $($shardRan.Count) steps in $([int]$shardSw.Elapsed.TotalSeconds) s, finished $shardDone, reports missing $($shardMissing.Count), uninstalled $($shardRep.uninstalled)"
  }
}
if ($shardRun) {
  if ($shardMissing.Count -gt 0 -or -not $shardRep.uninstalled) { exit 1 }
  exit 0
}
# QUEUE Q-227 phase 2: the headless render inventory of the INSTALLED exe (no window) - the fresh sample project
# (every object drawn or explained: exit 0), the patched sheet of the step `unsupported` (two placeholders, still exit 0)
# and the same sheet with the gate's test hook (record 97 judged as not drawn: silent, exit 3); checked below
$riF = Join-Path $Out "render_inventory.json"; $riuF = Join-Path $Out "render_inventory_unsupported.json"; $risF = Join-Path $Out "render_inventory_silent.json"
$riTop = Join-Path (Join-Path $Out "sample_unsupported") "Top.SchDoc"
$riCodes = @()
$riCodes += (Invoke-App @("--render-inventory", "`"$(Join-Path (Join-Path $Out 'sample_fresh') 'Demo.PrjPcb')`"", "`"$riF`"")).ExitCode
$riCodes += (Invoke-App @("--render-inventory", "`"$riTop`"", "`"$riuF`"")).ExitCode
$riCodes += (Invoke-App @("--render-inventory", "`"$riTop`"", "`"$risF`"", "--test-undrawn", "97")).ExitCode
# QUEUE Q-227 phase 5c: the same for a board - the patched board of the step `boardundrawn` (a pour without copper =
# one placeholder, one reader note, nothing silent: exit 0) and that board with the gate's test hook (tracks judged as
# not drawn: silent, exit 3); checked below
$ribF = Join-Path $Out "render_inventory_board.json"; $ribsF = Join-Path $Out "render_inventory_board_silent.json"
$ribPcb = Join-Path (Join-Path $Out "sample_boardundrawn") "Demo.PcbDoc"
$ribCodes = @()
$ribCodes += (Invoke-App @("--render-inventory", "`"$ribPcb`"", "`"$ribF`"")).ExitCode
$ribCodes += (Invoke-App @("--render-inventory", "`"$ribPcb`"", "`"$ribsF`"", "--test-undrawn-kind", "track")).ExitCode
# Audit F-E02: the INSTALLED exe driven through real clicks / typing in its own window (AccessKit tree, ui_driver.rs)
$sampleUi = Join-Path $Out "sample_ui"
$uiF = Join-Path $Out "ui_script.json"
$ui = Read-Json $uiF
$usF = Join-Path $Out "ui_script_start.json"
$us = Read-Json $usF
$sheetsOk = $sheetsOk -and ($us.ok -eq $true) -and ($us.steps_done -eq $us.steps_total); Note-Sheets 'install_test.ps1:203 $sheetsOk = $sheetsOk -and ($us.ok -eq $true) -and ($us.steps_done -eq $us.steps_total)'
# Q-356: Help > Connect an AI Assistant (MCP): both copied setup texts and the two ways to open the guide
$uagF = Join-Path $Out "ui_script_assistant_guide.json"
$uag = Read-Json $uagF
$sheetsOk = $sheetsOk -and ($uag.ok -eq $true) -and ($uag.steps_done -eq $uag.steps_total); Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($uag.ok -eq $true) -and ($uag.steps_done -eq $uag.steps_total)'
# the welcome tour of a first start, the quick guides and the light bulb
$utrF = Join-Path $Out "ui_script_tour.json"
$utr = Read-Json $utrF
$sheetsOk = $sheetsOk -and ($utr.ok -eq $true) -and ($utr.steps_done -eq $utr.steps_total); Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($utr.ok -eq $true) -and ($utr.steps_done -eq $utr.steps_total)'
$sheetsOk = $sheetsOk -and ($ui.ok -eq $true) -and ($ui.steps_done -eq $ui.steps_total) -and ($ui.steps_total -ge 30); Note-Sheets 'install_test.ps1:204 $sheetsOk = $sheetsOk -and ($ui.ok -eq $true) -and ($ui.steps_done -eq $ui.steps_total) -and ($ui.steps_total '
# R2–R5 editing paths through real pointer input (drag + Save, Ctrl+double-click, Gerber, library tab)
$sampleEd = Join-Path $Out "sample_edit"; $sampleFr = Join-Path $Out "sample_fresh"
$ueF = Join-Path $Out "ui_script_edit.json"
$ue = Read-Json $ueF
$saved = (Get-FileHash (Join-Path $sampleEd 'Top.SchDoc')).Hash -ne (Get-FileHash (Join-Path $sampleFr 'Top.SchDoc')).Hash
$sheetsOk = $sheetsOk -and ($ue.ok -eq $true) -and ($ue.steps_done -eq $ue.steps_total) -and $saved; Note-Sheets 'install_test.ps1:210 $sheetsOk = $sheetsOk -and ($ue.ok -eq $true) -and ($ue.steps_done -eq $ue.steps_total) -and $saved'
$sampleBd = Join-Path $Out "sample_board"
$ubF = Join-Path $Out "ui_script_board.json"
$ub = Read-Json $ubF
$sheetsOk = $sheetsOk -and ($ub.ok -eq $true) -and ($ub.steps_done -eq $ub.steps_total); Note-Sheets 'install_test.ps1:214 $sheetsOk = $sheetsOk -and ($ub.ok -eq $true) -and ($ub.steps_done -eq $ub.steps_total)'
$sampleTn = Join-Path $Out "sample_tune"
$utF = Join-Path $Out "ui_script_tune.json"
$ut = Read-Json $utF
$sheetsOk = $sheetsOk -and ($ut.ok -eq $true) -and ($ut.steps_done -eq $ut.steps_total); Note-Sheets 'install_test.ps1:218 $sheetsOk = $sheetsOk -and ($ut.ok -eq $true) -and ($ut.steps_done -eq $ut.steps_total)'
$samplePr = Join-Path $Out "sample_pair"
$upF = Join-Path $Out "ui_script_pair.json"
$up = Read-Json $upF
$sheetsOk = $sheetsOk -and ($up.ok -eq $true) -and ($up.steps_done -eq $up.steps_total); Note-Sheets 'install_test.ps1:222 $sheetsOk = $sheetsOk -and ($up.ok -eq $true) -and ($up.steps_done -eq $up.steps_total)'
# Q-503: Reports > Board Information... and Net Lengths...: the CSV files of the sample board (40 x 30 mm, one via, one
# through pad, SIG = one straight track of 9.398 mm)
$ubrF = Join-Path $Out "ui_script_boardreports.json"
$ubr = Read-Json $ubrF
function Get-ReportLines([string]$name) {
  $f = Join-Path (Join-Path (Join-Path $Out "sample_boardreports") "Project Outputs for Demo") "$name.csv"
  if (-not (Test-Path $f)) { return @() }
  # a CSV for a spreadsheet starts with the UTF-8 mark; without it the rows count as missing
  $raw = [System.IO.File]::ReadAllBytes($f)
  if ($raw.Length -lt 3 -or $raw[0] -ne 0xEF -or $raw[1] -ne 0xBB -or $raw[2] -ne 0xBF) { return @() }
  return @(Get-Content $f -Encoding UTF8)
}
$brGeneral = @(Get-ReportLines "Board Information - Demo - General")
$brHoles = @(Get-ReportLines "Board Information - Demo - Holes" | Select-Object -Skip 1 | ForEach-Object { $_.Split(",")[0] })
$brSig = @(Get-ReportLines "Net Lengths - Demo - Nets" | Where-Object { $_.StartsWith("SIG,") } | ForEach-Object { $_.Split(",")[2] })
$boardreportsOk = ($brGeneral -contains "Board width,40.000,mm") -and ($brGeneral -contains "Board height,30.000,mm") -and (($brHoles -join " ") -eq "0.305 1.016") -and (($brSig -join " ") -eq "9.398")
# Export Excel: one sheet per table, the length of SIG is a number in it, not a text
function Get-ReportSheets([string]$name) {
  $f = Join-Path (Join-Path (Join-Path $Out "sample_boardreports") "Project Outputs for Demo") "$name.xlsx"
  if (-not (Test-Path $f)) { return @() }
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $z = [System.IO.Compression.ZipFile]::OpenRead($f)
  try {
    return @($z.Entries | Where-Object { $_.FullName.StartsWith("xl/worksheets/sheet") } | Sort-Object FullName | ForEach-Object {
      $r = New-Object System.IO.StreamReader($_.Open())
      try { $r.ReadToEnd() } finally { $r.Dispose() }
    })
  } finally { $z.Dispose() }
}
$brInfoX = @(Get-ReportSheets "Board Information - Demo")
$brNetX = @(Get-ReportSheets "Net Lengths - Demo")
$boardreportsOk = $boardreportsOk -and ($brInfoX.Count -eq 6) -and ($brNetX.Count -eq 3) -and $brNetX[0].Contains("<v>9.398</v>")
$sheetsOk = $sheetsOk -and ($ubr.ok -eq $true) -and ($ubr.steps_done -eq $ubr.steps_total) -and $boardreportsOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($ubr.ok -eq $true) -and ($ubr.steps_done -eq $ubr.steps_total) -and $boardreportsOk'
$sampleLb = Join-Path $Out "sample_lib"
$ulF = Join-Path $Out "ui_script_library.json"
$ul = Read-Json $ulF
$libsChanged = @("Sample.SchLib", "Sample.PcbLib" | Where-Object { (Get-FileHash (Join-Path $sampleLb $_)).Hash -ne (Get-FileHash (Join-Path $sampleFr $_)).Hash }).Count
$sheetsOk = $sheetsOk -and ($ul.ok -eq $true) -and ($ul.steps_done -eq $ul.steps_total) -and ($libsChanged -eq 2); Note-Sheets 'install_test.ps1:227 $sheetsOk = $sheetsOk -and ($ul.ok -eq $true) -and ($ul.steps_done -eq $ul.steps_total) -and ($libsChanged -eq'
# owner click-test #2 item 1: Ctrl+F4 closes Start, View › Home / Window › Home re-open it, documents stay in the document area
$sampleLy = Join-Path $Out "sample_layout"
$uyF = Join-Path $Out "ui_script_layout.json"
$uy = Read-Json $uyF
$sheetsOk = $sheetsOk -and ($uy.ok -eq $true) -and ($uy.steps_done -eq $uy.steps_total); Note-Sheets 'install_test.ps1:232 $sheetsOk = $sheetsOk -and ($uy.ok -eq $true) -and ($uy.steps_done -eq $uy.steps_total)'
# R2 keyboard map (W97): C, C validate / T, D DRC / T, G, A repour / Ctrl+Tab / F1 typed over the documents
$sampleKs = Join-Path $Out "sample_keys"
$ukF = Join-Path $Out "ui_script_keys.json"
$uk = Read-Json $ukF
$tk = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleKs 'Top.SchDoc')))
$keysOk = ($tk -match '\|RECORD=4\|([^\x00]*\|)?Location\.X=600\|[^\x00]*\|Text=Text') -and ($tk -match '\|RECORD=22\|([^\x00]*\|)?Location\.X=700\|[^\x00]*\|Symbol=Checkbox') -and ($tk -match '\|RECORD=15\|([^\x00]*\|)?Location\.X=500\|Location\.Y=350\|XSize=200\|YSize=100')
$sheetsOk = $sheetsOk -and ($uk.ok -eq $true) -and ($uk.steps_done -eq $uk.steps_total) -and $keysOk; Note-Sheets 'install_test.ps1:239 $sheetsOk = $sheetsOk -and ($uk.ok -eq $true) -and ($uk.steps_done -eq $uk.steps_total) -and $keysOk'
# owner click-test #4 items 1 + 2: rubber-band selection + editable part Properties, saved
$samplePr = Join-Path $Out "sample_props"
$uprF = Join-Path $Out "ui_script_props.json"
$upr = Read-Json $uprF
$tpr = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePr 'Child.SchDoc')))
$propsOk = ($tpr -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=320\|') -and ($tpr -match '\|RECORD=34\|([^\x00]*\|)?Text=R7\|') -and ($tpr -match '\|RECORD=41\|([^\x00]*\|)?Name=Parameter1')
$sheetsOk = $sheetsOk -and ($upr.ok -eq $true) -and ($upr.steps_done -eq $upr.steps_total) -and $propsOk; Note-Sheets 'install_test.ps1:246 $sheetsOk = $sheetsOk -and ($upr.ok -eq $true) -and ($upr.steps_done -eq $upr.steps_total) -and $propsOk'
# owner click-test #4 item 2 on the board: PCB Properties – track Width, via Diameter, component Location X, saved
$sampleBp = Join-Path $Out "sample_bprops"
$ubpF = Join-Path $Out "ui_script_bprops.json"
$ubp = Read-Json $ubpF
$tbBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleBp 'Demo.PcbDoc'))
$tb = [System.Text.Encoding]::GetEncoding(28591).GetString($tbBytes)
function Get-I32Pattern([int[]]$vals) { $b = New-Object System.Collections.Generic.List[byte]; foreach ($v in $vals) { $b.AddRange([System.BitConverter]::GetBytes([int32]$v)) }; [System.Text.Encoding]::GetEncoding(28591).GetString($b.ToArray()) }
$bpropsOk = ($tb.Contains('|X=700mil|')) -and ($tb.Contains((Get-I32Pattern @(6300000, 6000000, 10000000, 6000000, 196850)))) -and ($tb.Contains((Get-I32Pattern @(10000000, 6000000, 472441, 120000)))) -and ($tb.Contains([string][char]2 + 'R7')) -and ($tb.Contains([string][char]3 + '4k7')) -and (-not $tb.Contains([string][char]2 + 'R1')) -and ($tb.Contains('|ROTATION= 3.00000000000000E+0001|')) -and ($tb.Contains((Get-I32Pattern @(11811024, 6346410))))
$sheetsOk = $sheetsOk -and ($ubp.ok -eq $true) -and ($ubp.steps_done -eq $ubp.steps_total) -and $bpropsOk; Note-Sheets 'install_test.ps1:255 $sheetsOk = $sheetsOk -and ($ubp.ok -eq $true) -and ($ubp.steps_done -eq $ubp.steps_total) -and $bpropsOk'
# R3 locked parts: Properties › Locked, a drag opens Confirm (No = stays, Yes = follows to the next click), saved
$sampleLk = Join-Path $Out "sample_locked"
$ulkF = Join-Path $Out "ui_script_locked.json"
$ulk = Read-Json $ulkF
$tl = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleLk 'Demo.PcbDoc')))
$r1 = @($tl -split '\|LAYER=' | Where-Object { $_.Contains('SOURCEDESIGNATOR=R1|') })
$lockedOk = ($r1.Count -eq 1) -and ($r1[0].Contains('LOCKED=TRUE')) -and (-not ('|LAYER=' + $r1[0]).Contains('|X=600mil|'))
$sheetsOk = $sheetsOk -and ($ulk.ok -eq $true) -and ($ulk.steps_done -eq $ulk.steps_total) -and $lockedOk; Note-Sheets 'install_test.ps1:263 $sheetsOk = $sheetsOk -and ($ulk.ok -eq $true) -and ($ulk.steps_done -eq $ulk.steps_total) -and $lockedOk'
# R3 locked free pad (same check as install_test.sh, Q-003 parity): the TH pad at (300,900) mil (geometry block: layer
# byte 74 = 0x4A, flags u16, 10 bytes, x / y i32 in 1e-4 mil) saved with the head lock bit 0x0004 CLEAR, still in place
$sampleLpd = Join-Path $Out "sample_lockpad"
$ulpdF = Join-Path $Out "ui_script_lockpad.json"
$ulpd = Read-Json $ulpdF
$lpdBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleLpd 'Demo.PcbDoc'))
$lpdText = [System.Text.Encoding]::GetEncoding(28591).GetString($lpdBytes)
$lpdXY = Get-I32Pattern @(3000000, 9000000)
$lpdFlags = @()
$i = $lpdText.IndexOf($lpdXY, [System.StringComparison]::Ordinal)
while ($i -ge 0) {
  if (($i -ge 13) -and ($lpdBytes[$i - 13] -eq 0x4A)) { $lpdFlags += [BitConverter]::ToUInt16($lpdBytes, $i - 12) }
  $i = $lpdText.IndexOf($lpdXY, $i + 1, [System.StringComparison]::Ordinal)
}
$lockpadOk = ($lpdFlags.Count -eq 1) -and (($lpdFlags[0] -band 4) -eq 0)
$sheetsOk = $sheetsOk -and ($ulpd.ok -eq $true) -and ($ulpd.steps_done -eq $ulpd.steps_total) -and $lockpadOk; Note-Sheets 'install_test.ps1:279 $sheetsOk = $sheetsOk -and ($ulpd.ok -eq $true) -and ($ulpd.steps_done -eq $ulpd.steps_total) -and $lockpadOk'
# R3 locked primitives (same check as install_test.sh, Q-003 parity): the free track (x 630 -> 1000 mil, 1e-4 mil
# units, y1 = y2) saved moved off y = 600 mil with the head lock bit 0x0004 CLEAR (flags u16 12 bytes before x1)
$sampleLpr = Join-Path $Out "sample_lockprim"
$ulprF = Join-Path $Out "ui_script_lockprim.json"
$ulpr = Read-Json $ulprF
$lprBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleLpr 'Demo.PcbDoc'))
$lprText = [System.Text.Encoding]::GetEncoding(28591).GetString($lprBytes)
$lprX1 = Get-I32Pattern @(6300000)
$lprHits = 0; $lprUnlocked = 0; $lprMoved = 0
$i = $lprText.IndexOf($lprX1, [System.StringComparison]::Ordinal)
while ($i -ge 0) {
  if (($i -ge 12) -and ($i + 16 -le $lprBytes.Length) -and ([BitConverter]::ToInt32($lprBytes, $i + 8) -eq 10000000) -and ([BitConverter]::ToInt32($lprBytes, $i + 4) -eq [BitConverter]::ToInt32($lprBytes, $i + 12))) {
    $lprHits++
    if (([BitConverter]::ToUInt16($lprBytes, $i - 12) -band 4) -eq 0) { $lprUnlocked++ }
    if ([BitConverter]::ToInt32($lprBytes, $i + 4) -ne 6000000) { $lprMoved++ }
    $i = $lprText.IndexOf($lprX1, $i + 16, [System.StringComparison]::Ordinal)
  } else {
    $i = $lprText.IndexOf($lprX1, $i + 1, [System.StringComparison]::Ordinal)
  }
}
$lockprimOk = ($lprHits -eq 1) -and ($lprUnlocked -eq 1) -and ($lprMoved -eq 1)
$sheetsOk = $sheetsOk -and ($ulpr.ok -eq $true) -and ($ulpr.steps_done -eq $ulpr.steps_total) -and $lockprimOk; Note-Sheets 'install_test.ps1:301 $sheetsOk = $sheetsOk -and ($ulpr.ok -eq $true) -and ($ulpr.steps_done -eq $ulpr.steps_total) -and $lockprimOk'
# R3 / W97 Ctrl+arrow: R1 nudged by Ctrl+Right (0.1 mm) + Ctrl+Shift+Right (1 mm), saved at X = 600 mil + 1.1 mm
$sampleNu = Join-Path $Out "sample_nudge"
$unuF = Join-Path $Out "ui_script_nudge.json"
$unu = Read-Json $unuF
$tnu = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleNu 'Demo.PcbDoc')))
$rnu = @($tnu -split '\|LAYER=' | Where-Object { $_.Contains('SOURCEDESIGNATOR=R1|') })
$xnu = if ($rnu.Count -eq 1) { [regex]::Match('|' + $rnu[0], '\|X=([0-9.]+)mil\|') } else { $null }
$nudgeOk = ($null -ne $xnu) -and $xnu.Success -and ([math]::Abs([double]::Parse($xnu.Groups[1].Value, [System.Globalization.CultureInfo]::InvariantCulture) - (600 + 1.1 / 0.0254)) -lt 0.01) -and ('|' + $rnu[0]).Contains('|Y=600mil|')
$sheetsOk = $sheetsOk -and ($unu.ok -eq $true) -and ($unu.steps_done -eq $unu.steps_total) -and $nudgeOk; Note-Sheets 'install_test.ps1:310 $sheetsOk = $sheetsOk -and ($unu.ok -eq $true) -and ($unu.steps_done -eq $unu.steps_total) -and $nudgeOk'
# brand slices 1–2 (BRAND.md): the installed exe carries the brand icon group (resource id 1, linked by build.rs) and the
# app starts in the dark brand theme with IBM Plex; View › Theme › Light / Dark switch the chrome
Add-Type -Namespace TrBrand -Name Res -MemberDefinition @"
[DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern System.IntPtr LoadLibraryExW(string f, System.IntPtr h, uint flags);
[DllImport("kernel32.dll", SetLastError = true)] public static extern System.IntPtr FindResourceW(System.IntPtr m, System.IntPtr name, System.IntPtr type);
[DllImport("kernel32.dll", SetLastError = true)] public static extern uint SizeofResource(System.IntPtr m, System.IntPtr r);
[DllImport("kernel32.dll")] public static extern bool FreeLibrary(System.IntPtr m);
"@
$hm = [TrBrand.Res]::LoadLibraryExW($exe.FullName, [System.IntPtr]::Zero, 2)
$grp = [TrBrand.Res]::FindResourceW($hm, [System.IntPtr]1, [System.IntPtr]14)
$iconGroupBytes = if ($grp -ne [System.IntPtr]::Zero) { [TrBrand.Res]::SizeofResource($hm, $grp) } else { 0 }
[TrBrand.Res]::FreeLibrary($hm) | Out-Null
$uthF = Join-Path $Out "ui_script_theme.json"
$uth = Read-Json $uthF
# tester issue #4: the sample title block's embedded logo is drawn in the installed app
$sampleTb = Join-Path $Out "sample_tblock"
$utbF = Join-Path $Out "ui_script_titleblock.json"
$utb = Read-Json $utbF
$sheetsOk = $sheetsOk -and ($utb.ok -eq $true) -and ($utb.steps_done -eq $utb.steps_total); Note-Sheets 'install_test.ps1:329 $sheetsOk = $sheetsOk -and ($utb.ok -eq $true) -and ($utb.steps_done -eq $utb.steps_total)'
# QUEUE Q-240: Standard title block (A4 drawn as measured, unknown sheet style placeholder + Messages line) and parameter precedence
# (document value * -> project parameter); every byte patch of the sample hit exactly once
$utbp = Read-Json (Join-Path $Out "ui_script_tbprec.json")
$tbpHitsF = Join-Path $Out "patch_tbprec.txt"
$tbpHits = ""; if (Test-Path $tbpHitsF) { $tbpHits = (Get-Content $tbpHitsF -Raw).Trim() }
$tbprecOk = ($utbp.ok -eq $true) -and ($utbp.steps_done -eq $utbp.steps_total) -and ($tbpHits -eq "1 1 1 1")
Write-Host "Q-240 tbprec $tbprecOk $($utbp.steps_done) / $($utbp.steps_total) patch hits $tbpHits"
$sheetsOk = $sheetsOk -and $tbprecOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $tbprecOk'
# QUEUE Q-030: measured reference zones of the standard sheet styles - A2 (Top.SchDoc patched) exactly 24 labels,
# A1 (Child.SchDoc patched) exactly 32; both byte patches hit exactly once
$uzn = Read-Json (Join-Path $Out "ui_script_zones.json")
$znHitsF = Join-Path $Out "patch_zones.txt"
$znHits = ""; if (Test-Path $znHitsF) { $znHits = (Get-Content $znHitsF -Raw).Trim() }
$znA2 = ""; $znA1 = ""
foreach ($x in @($uzn.steps)) { if ("$($x.path)".StartsWith("A2 zones")) { $znA2 = "$($x.detail)" }; if ("$($x.path)".StartsWith("A1 zones")) { $znA1 = "$($x.detail)" } }
$zonesOk = ($uzn.ok -eq $true) -and ($uzn.steps_done -eq $uzn.steps_total) -and ($znHits -eq "1 1") -and $znA2.StartsWith("zone_labels 24 ") -and $znA1.StartsWith("zone_labels 32 ")
Write-Host "Q-030 zones $zonesOk $($uzn.steps_done) / $($uzn.steps_total) patch hits $znHits A2 $znA2 A1 $znA1"
$sheetsOk = $sheetsOk -and $zonesOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $zonesOk'
# QUEUE Q-428: ReferenceZonesOn=T (Top.SchDoc patched, one hit) draws no zone label; a new sheet draws its 16
$uzo = Read-Json (Join-Path $Out "ui_script_zonesoff.json")
$zoHitsF = Join-Path $Out "patch_zonesoff.txt"
$zoHits = ""; if (Test-Path $zoHitsF) { $zoHits = (Get-Content $zoHitsF -Raw).Trim() }
$zoOff = ""; $zoNew = ""
foreach ($x in @($uzo.steps)) { if ("$($x.path)".StartsWith("zones off")) { $zoOff = "$($x.detail)" }; if ("$($x.path)".StartsWith("new sheet")) { $zoNew = "$($x.detail)" } }
$zonesOffOk = ($uzo.ok -eq $true) -and ($uzo.steps_done -eq $uzo.steps_total) -and ($zoHits -eq "1") -and $zoOff.StartsWith("zone_labels 0 ") -and $zoNew.StartsWith("zone_labels 16 ")
Write-Host "Q-428 zonesoff $zonesOffOk $($uzo.steps_done) / $($uzo.steps_total) patch hits $zoHits off $zoOff new $zoNew"
$sheetsOk = $sheetsOk -and $zonesOffOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $zonesOffOk'
# tester issue #3: the Top sheet's Clip to Area note shows object mentions as names, rows that do not fit are left out
$umenF = Join-Path $Out "ui_script_mention.json"
$umen = Read-Json $umenF
$sheetsOk = $sheetsOk -and ($umen.ok -eq $true) -and ($umen.steps_done -eq $umen.steps_total); Note-Sheets 'install_test.ps1:333 $sheetsOk = $sheetsOk -and ($umen.ok -eq $true) -and ($umen.steps_done -eq $umen.steps_total)'
# brand slice 4: command palette (Ctrl+Shift+P) – part jump, net selection, Escape
$samplePl = Join-Path $Out "sample_palette"
$uplF = Join-Path $Out "ui_script_palette.json"
$upl = Read-Json $uplF
$sheetsOk = $sheetsOk -and ($upl.ok -eq $true) -and ($upl.steps_done -eq $upl.steps_total); Note-Sheets 'install_test.ps1:338 $sheetsOk = $sheetsOk -and ($upl.ok -eq $true) -and ($upl.steps_done -eq $upl.steps_total)'
# brand item 4: Messages panel (columns, severity chips, filter field, Compile log / Find results tabs)
$sampleMs = Join-Path $Out "sample_messages"
$umsF = Join-Path $Out "ui_script_messages.json"
$ums = Read-Json $umsF
$sheetsOk = $sheetsOk -and ($ums.ok -eq $true) -and ($ums.steps_done -eq $ums.steps_total); Note-Sheets 'install_test.ps1:343 $sheetsOk = $sheetsOk -and ($ums.ok -eq $true) -and ($ums.steps_done -eq $ums.steps_total)'
# brand item 4: board 2D / 3D switch
$sampleV3 = Join-Path $Out "sample_view3d"
$uv3F = Join-Path $Out "ui_script_view3d.json"
$uv3 = Read-Json $uv3F
$sheetsOk = $sheetsOk -and ($uv3.ok -eq $true) -and ($uv3.steps_done -eq $uv3.steps_total); Note-Sheets 'install_test.ps1:348 $sheetsOk = $sheetsOk -and ($uv3.ok -eq $true) -and ($uv3.steps_done -eq $uv3.steps_total)'
# QUEUE Q-396: view3dpresets - every preset of View > 3D View Control by menu, right-click menu and key (asserted by the
# script from the label of the 3D view); here: the screenshot of the isometric view is a PNG file
$uvp396 = Read-Json (Join-Path $Out "ui_script_view3dpresets.json")
$vp396Path = Join-Path (Join-Path $Out "sample_view3dpresets") "view3dpresets.png"
$vp396Shot = $false
if (Test-Path -LiteralPath $vp396Path) {
  $vp396Png = [System.IO.File]::ReadAllBytes($vp396Path)
  $vp396Shot = ($vp396Png.Length -gt 5000) -and ([System.BitConverter]::ToString($vp396Png, 0, 8) -eq "89-50-4E-47-0D-0A-1A-0A")
}
$view3dpresetsOk = $vp396Shot -and ($uvp396.ok -eq $true) -and ($uvp396.steps_done -eq $uvp396.steps_total)
$sheetsOk = $sheetsOk -and $view3dpresetsOk; Note-Sheets 'install_test.ps1 Q-396 view3dpresetsOk'
Write-Host "Q-396 view3dpresets $view3dpresetsOk $($uvp396.steps_done) / $($uvp396.steps_total) screenshot=$vp396Shot"
# symboldraw - the arc and the polygon drawn in the library editor are in the saved library, as parts of the symbol
$usdraw = Read-Json (Join-Path $Out "ui_script_symboldraw.json")
$sdLib = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_symboldraw") "Sample.SchLib")))
$sdSaved = $sdLib.Contains('|RECORD=12|IsNotAccesible=T|OwnerPartId=1|') -and $sdLib.Contains('|RECORD=7|IsNotAccesible=T|OwnerPartId=1|')
$symdrawOk = $sdSaved -and ($usdraw.ok -eq $true) -and ($usdraw.steps_done -eq $usdraw.steps_total)
$sheetsOk = $sheetsOk -and $symdrawOk; Note-Sheets 'install_test.ps1 symdrawOk'
Write-Host "symboldraw saved=$sdSaved $($usdraw.steps_done)/$($usdraw.steps_total)"
# Q-509: symbolwizard - the part made from pins.csv is in the library (2 parts, the negated name) and on the saved sheet
$usw509 = Read-Json (Join-Path $Out "ui_script_symbolwizard.json")
function Get-SwText([string]$file) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_symbolwizard") $file))) }
$swLib = Get-SwText "Sample.SchLib"; $swDoc = Get-SwText "Child.SchDoc"
$swSaved = $swLib.Contains('|LIBREFERENCE=WIZ6|') -and $swLib.Contains([string][char]10 + 'R\E\S\E\T\' + [char]1 + '2') -and $swDoc.Contains('|LibReference=WIZ6|') -and $swDoc.Contains('|Name=R\E\S\E\T\|')
$symwizOk = $swSaved -and ($usw509.ok -eq $true) -and ($usw509.steps_done -eq $usw509.steps_total)
$sheetsOk = $sheetsOk -and $symwizOk; Note-Sheets 'install_test.ps1 Q-509 symwizOk'
Write-Host "Q-509 symbolwizard saved=$swSaved $($usw509.steps_done)/$($usw509.steps_total)"
# R5 library wizard: two footprints written through the wizard window, both in the saved Sample.PcbLib
$sampleFw = Join-Path $Out "sample_fpwizard"
# R5 batch import: a wizard batch file in the reference's CSV format next to the project (2 good chip rows + 1 with min > max)
# audit F-E10 slice: the reference's SOT23 (quoted PinOrder) and QFP batch families, one row each
# QFN batch family (same file as install_test.sh writes; the fpwizard ui-script imports it -> "8 footprints")
$ufwF = Join-Path $Out "ui_script_fpwizard.json"
$ufw = Read-Json $ufwF
$fwLib = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleFw 'Sample.PcbLib')))
$fwOk = $fwLib.Contains('|PATTERN=RESC1608X55L|') -and $fwLib.Contains('|PATTERN=SOIC127P600X175-14N|')
# 3D bodies: chip 0603 L = 2 end caps + body, SOIC = 1 body on A1 0.1 mm
$fwChipBodies = ([regex]::Matches($fwLib, [regex]::Escape('STANDOFFHEIGHT=0mil|OVERALLHEIGHT=21.6535mil|'))).Count
$fwSoicBodies = ([regex]::Matches($fwLib, [regex]::Escape('STANDOFFHEIGHT=3.937mil|OVERALLHEIGHT=68.8976mil|'))).Count
$fwOk = $fwOk -and ($fwChipBodies -eq 3) -and ($fwSoicBodies -eq 1)
# batch import: both good rows saved, the bad row not
$fwOk = $fwOk -and $fwLib.Contains('|PATTERN=E2B_SOT23-5|') -and $fwLib.Contains('|PATTERN=E2B_LQFP64|')
$fwOk = $fwOk -and $fwLib.Contains('|PATTERN=E2B_R0603|') -and $fwLib.Contains('|PATTERN=E2B_C0402|') -and (-not $fwLib.Contains('|PATTERN=BAD|'))
$sheetsOk = $sheetsOk -and ($ufw.ok -eq $true) -and ($ufw.steps_done -eq $ufw.steps_total) -and $fwOk; Note-Sheets 'install_test.ps1:365 $sheetsOk = $sheetsOk -and ($ufw.ok -eq $true) -and ($ufw.steps_done -eq $ufw.steps_total) -and $fwOk'
# audit F-E08: toast › Open folder is NOT clicked on Windows here – ShellExecuteW would open an Explorer window on the
# runner's desktop; the Windows path stays an owner click-test item (Linux: ui-script openfolder with a stand-in portal)
# brand item 4: toasts with an action (ERC finished › Show, Gerber written › Open folder shown, close)
$sampleTo = Join-Path $Out "sample_toast"
$utoF = Join-Path $Out "ui_script_toast.json"
$uto = Read-Json $utoF
$sheetsOk = $sheetsOk -and ($uto.ok -eq $true) -and ($uto.steps_done -eq $uto.steps_total); Note-Sheets 'install_test.ps1:372 $sheetsOk = $sheetsOk -and ($uto.ok -eq $true) -and ($uto.steps_done -eq $uto.steps_total)'
# brand item 4: PCB layer-set picker (Signal / NonSignal / All Layers)
$sampleLs = Join-Path $Out "sample_layersets"
$ulsF = Join-Path $Out "ui_script_layersets.json"
$uls = Read-Json $ulsF
$sheetsOk = $sheetsOk -and ($uls.ok -eq $true) -and ($uls.steps_done -eq $uls.steps_total); Note-Sheets 'install_test.ps1:377 $sheetsOk = $sheetsOk -and ($uls.ok -eq $true) -and ($uls.steps_done -eq $uls.steps_total)'
# brand item 4: Inspector routing panel (MODE / CORNERS, typed width routed, LENGTH)
$sampleRp = Join-Path $Out "sample_routepanel"
$urpF = Join-Path $Out "ui_script_routepanel.json"
$urp = Read-Json $urpF
$sheetsOk = $sheetsOk -and ($urp.ok -eq $true) -and ($urp.steps_done -eq $urp.steps_total); Note-Sheets 'install_test.ps1:382 $sheetsOk = $sheetsOk -and ($urp.ok -eq $true) -and ($urp.steps_done -eq $urp.steps_total)'
# Q-042 step 8 (spec §7 / §8): the router in the installed app. (a) route_budget.json: every session kind made its 600
# preview updates on the dense board with p95 < 16 ms; (b) the six router ui-scripts – drag with push (dragshove),
# look-ahead, pair arc corners, pair / skew tuning, Matched Lengths – ran to the end, each prints the preview times the
# app measured, and the boards they saved hold the copper: the count Save reports and the records that start at the
# points the script clicked (router-computed coordinates are not compared – the scripts read those in Properties)
$rb = Read-Json $rbF
$rbRows = @($rb.rows)
foreach ($r in $rbRows) { Write-Host ("Q-042 budget {0,-14} {1,4} updates  p50 {2:F3} ms  p95 {3:F3} ms  max {4:F3} ms  {5}" -f $r.kind, $r.updates, $r.p50_ms, $r.p95_ms, $r.max_ms, $(if ($r.ok) { "ok" } else { "OVER" })) }
$routeBudgetOk = ($rb.ok -eq $true) -and ($rbRows.Count -eq 7) -and (@($rbRows | Where-Object { ($_.updates -ne 600) -or ($_.p95_ms -ge 16.0) }).Count -eq 0)
Write-Host "Q-042 route budget $routeBudgetOk (board items $($rb.board.items), import $($rb.board.import_ms) ms)"
$q42Files = [ordered]@{ dragshove = "ui_script_dragshove.json"; lookahead = "ui_script_lookahead.json"; pairarc = "ui_script_pairarc.json"; tunepair = "ui_script_tunepair.json"; tuneskew = "ui_script_tuneskew.json"; matched = "ui_script_matched.json"; tuneclip = "ui_script_tuneclip.json"; tunepairarc = "ui_script_tunepairarc.json"; routemodes = "ui_script_routemodes.json"; routekeys = "ui_script_routekeys.json"; gloss = "ui_script_gloss.json"; loopremoval = "ui_script_loopremoval.json"; follow = "ui_script_follow.json"; autotune = "ui_script_autotune.json" }
# records (x1, y1, x2, y2, width in 1e-4 mil): the SIG track the script placed and never moved; the first piece of the
# dragged GND track (its start stays); the first head piece from the GND pad; the P member's piece from pad P1
function Get-Q42Pattern([int[]]$head, [int]$anyInts) { [regex]::Escape((Get-I32Pattern $head)) + "[\s\S]{$(4 * $anyInts)}" + [regex]::Escape((Get-I32Pattern @(100000))) }
$q42Want = @{
  dragshove = @{ min = 4; max = 4; pats = @([regex]::Escape((Get-I32Pattern @(10511811, 11299213, 15000000, 11299213, 100000))), (Get-Q42Pattern @(10511811, 10984252) 2)) }
  lookahead = @{ min = 2; max = 2; pats = @((Get-Q42Pattern @(5700000, 6000000, 5700000) 1)) }
  pairarc = @{ min = 8; max = 8; pats = @((Get-Q42Pattern @(2519685, 3228346, 2519685) 1)) }
  tunepair = @{ min = 14; max = 100000; pats = @((Get-Q42Pattern @(2519685, 3228346, 2519685) 1)) }
  tuneskew = @{ min = 10; max = 100000; pats = @((Get-Q42Pattern @(2519685, 3228346, 2519685) 1)) }
  # tuneclip: five full bumps of eight pieces and the ends, the first piece from the SIG pad to the pattern
  tuneclip = @{ min = 41; max = 41; pats = @(([regex]::Escape((Get-I32Pattern @(6300000, 6000000))) + "[\s\S]{4}" + [regex]::Escape((Get-I32Pattern @(6000000, 100000))))) }
  # tunepairarc: the straight pieces and the arcs of both members, the first piece from pad P1
  tunepairarc = @{ min = 19; max = 19; pats = @((Get-Q42Pattern @(2519685, 3228346, 2519685) 1)) }
  # Q-051 routemodes: the crossing track where Place > Line put it, the first piece from the GND pad, the Stop At
  # First Obstacle piece (its end x is checked below)
  routemodes = @{ min = 8; max = 8; pats = @([regex]::Escape((Get-I32Pattern @(7480315, 7007874, 7480315, 10000000, 100000))), (Get-Q42Pattern @(5700000, 6000000, 5700000) 1), ([regex]::Escape((Get-I32Pattern @(5708661, 8503937))) + "[\s\S]{4}" + [regex]::Escape((Get-I32Pattern @(8503937, 100000))))) }
  # Q-051 gloss: the ONE track Gloss Selected put between the ends of the detour's outer tracks, and the GND track
  # from the pad at the width Retrace Selected gave it (0.508 mm)
  gloss = @{ min = 5; max = 5; pats = @([regex]::Escape((Get-I32Pattern @(11417323, 11023622, 14173228, 11023622, 100000))), [regex]::Escape((Get-I32Pattern @(5700000, 6000000, 5700000, 8495276, 200000)))) }
  # Q-051 loopremoval: the script ends with loop removal OFF - the old SIG track (pad to via) is in the file beside
  # the piece of the second re-route that starts at the clicked corner (20, 17) mm
  # 3 added since Q-178: the re-route's first stretch from the pad ran ON the old track (630 to 718 mil at y = 600 mil,
  # same net and width) - it is no longer placed a second time; the route goes on from the old track at 718 mil
  loopremoval = @{ min = 3; max = 3; pats = @([regex]::Escape((Get-I32Pattern @(6300000, 6000000, 10000000, 6000000, 100000))), (Get-Q42Pattern @(7874016, 6692913) 2)) }
  # Q-051 follow: the GND track placed along the SIG track (y = 600 mil, 10 mil wide) - from x = 18 to 24 mm at
  # y = 620.0002 mil: two half widths + the 10 mil clearance above it
  follow = @{ min = 4; max = 4; pats = @([regex]::Escape((Get-I32Pattern @(7086614, 6200002, 9448819, 6200002, 100000)))) }
  # Q-051 autotune: the GND track from the pad became a pattern (10 pieces; its first piece still starts at the pad);
  # the report page is checked below
  autotune = @{ min = 10; max = 10; pats = @((Get-Q42Pattern @(5700000, 6000000, 5700000) 1)) }
}
$q42Fresh = [System.Text.Encoding]::Unicode.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fresh") "Demo.PcbDoc")))
$q42Ok = $true
$q42Rep = [ordered]@{}
foreach ($q42N in $q42Files.Keys) {
  $q42U = Read-Json (Join-Path $Out $q42Files[$q42N])
  $q42Done = ($q42U.ok -eq $true) -and ($q42U.steps_done -eq $q42U.steps_total)
  $q42Saved = $true; $q42Added = $null
  $q42W = $q42Want[$q42N]
  if ($q42W) {
    $q42Bytes = [System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_$q42N") "Demo.PcbDoc"))
    $q42Text = [System.Text.Encoding]::GetEncoding(28591).GetString($q42Bytes)
    $q42Added = -1
    foreach ($q42S in @($q42U.steps | Where-Object { "$($_.path)".StartsWith("Messages: Saved") })) { $q42M = [regex]::Match("$($q42S.detail)", "(\d+) added"); if ($q42M.Success) { $q42Added = [int]$q42M.Groups[1].Value } }
    $q42Saved = ($q42Added -ge $q42W.min) -and ($q42Added -le $q42W.max)
    foreach ($q42P in $q42W.pats) { if (-not [regex]::IsMatch($q42Text, $q42P)) { $q42Saved = $false } }
    # the arcs of the two members went into a new Arcs6 storage (the fresh sample has none)
    if ($q42N -in @("pairarc", "tunepairarc")) { $q42Saved = $q42Saved -and [System.Text.Encoding]::Unicode.GetString($q42Bytes).Contains("Arcs6") -and (-not $q42Fresh.Contains("Arcs6")) }
  }
  # every script that runs a router session reports its preview times (matched only opens a window)
  $q42Timed = ($q42N -eq "matched")
  $q42Pv = $q42U.extra.preview_ms
  if ($q42Pv) { foreach ($q42K in $q42Pv.PSObject.Properties) { $q42Timed = $true; Write-Host ("Q-042 preview {0,-9} {1,-10} {2,4} updates  p50 {3:F3} ms  p95 {4:F3} ms  max {5:F3} ms" -f $q42N, $q42K.Name, $q42K.Value.updates, $q42K.Value.p50_ms, $q42K.Value.p95_ms, $q42K.Value.max_ms) } }
  $q42Rep[$q42N] = [ordered]@{ ok = $q42U.ok; steps = "$($q42U.steps_done)/$($q42U.steps_total)"; added = $q42Added; saved_ok = $q42Saved; preview_ms = $q42Pv }
  Write-Host "Q-042 $q42N $q42Done saved $q42Saved added $q42Added"
  $q42Ok = $q42Ok -and $q42Done -and $q42Saved -and $q42Timed
}
# Q-051 spec §2: the Stop At First Obstacle head ends at the clearance (0.254 mm) in front of the crossing track
# (centre x = 19.0 mm, both tracks 0.254 mm wide) - never closer, at most the file-grid snap and 20 um further
$q51Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_routemodes") "Demo.PcbDoc")))
$q51M = [regex]::Match($q51Text, ([regex]::Escape((Get-I32Pattern @(5708661, 8503937))) + "([\s\S]{4})" + [regex]::Escape((Get-I32Pattern @(8503937, 100000)))))
$q51Gap = -1.0
if ($q51M.Success) { $q51Gap = 19.0 - 0.254 - [System.BitConverter]::ToInt32([System.Text.Encoding]::GetEncoding(28591).GetBytes($q51M.Groups[1].Value), 0) * 0.00000254 }
$q51StopOk = ($q51Gap -ge 0.25399) -and ($q51Gap -le 0.2741)
Write-Host ("Q-051 stop-at-first gap {0:F4} mm {1}" -f $q51Gap, $q51StopOk)
# Q-051 spec §6: Automatic Length Tuning wrote its report page into the project's output folder, with the GND row
$q51Rep = Join-Path (Join-Path (Join-Path $Out "sample_autotune") "Project Outputs for Demo") "Length Tuning Report - Demo.html"
$q51ReportOk = (Test-Path $q51Rep) -and ([System.IO.File]::ReadAllText($q51Rep).Contains("<td>GND</td>"))
Write-Host "Q-051 length tuning report $q51ReportOk"
$sheetsOk = $sheetsOk -and $routeBudgetOk -and $q42Ok -and $q51StopOk -and $q51ReportOk; Note-Sheets 'install_test.ps1:457 $sheetsOk = $sheetsOk -and $routeBudgetOk -and $q42Ok -and $q51StopOk -and $q51ReportOk'
# brand slice 4: status bar fields (Grid / Snap / Units / Zoom) and the wire mode hint
$sampleSt = Join-Path $Out "sample_status"
$ustF = Join-Path $Out "ui_script_status.json"
$ust = Read-Json $ustF
$sheetsOk = $sheetsOk -and ($ust.ok -eq $true) -and ($ust.steps_done -eq $ust.steps_total); Note-Sheets 'install_test.ps1:462 $sheetsOk = $sheetsOk -and ($ust.ok -eq $true) -and ($ust.steps_done -eq $ust.steps_total)'
# tester issue #1: a panel tab dropped freely on another panel docks there
$uddF = Join-Path $Out "ui_script_dockdrop.json"
$udd = Read-Json $uddF
$sheetsOk = $sheetsOk -and ($udd.ok -eq $true) -and ($udd.steps_done -eq $udd.steps_total); Note-Sheets 'install_test.ps1:466 $sheetsOk = $sheetsOk -and ($udd.ok -eq $true) -and ($udd.steps_done -eq $udd.steps_total)'
# owner regression 2026-11-07 (Nightly 5c88e54): Start / a document dropped on a panel snaps back, sheets open in the
# document area; default layout never uses the bottom area (permanent)
$sampleDoc = Join-Path $Out "sample_docdrop"
$udocF = Join-Path $Out "ui_script_docdrop.json"
$udoc = Read-Json $udocF
$sheetsOk = $sheetsOk -and ($udoc.ok -eq $true) -and ($udoc.steps_done -eq $udoc.steps_total); Note-Sheets 'install_test.ps1:472 $sheetsOk = $sheetsOk -and ($udoc.ok -eq $true) -and ($udoc.steps_done -eq $udoc.steps_total)'
# owner 2026-11-07: the sheet keeps the document's colours; border with reference zones (permanent)
$sampleShd = Join-Path $Out "sample_sheetdoc"
$ushdF = Join-Path $Out "ui_script_sheetdoc.json"
$ushd = Read-Json $ushdF
$sheetsOk = $sheetsOk -and ($ushd.ok -eq $true) -and ($ushd.steps_done -eq $ushd.steps_total); Note-Sheets 'install_test.ps1:477 $sheetsOk = $sheetsOk -and ($ushd.ok -eq $true) -and ($ushd.steps_done -eq $ushd.steps_total)'
# owner 2026-11-07: text frame properties editable (Clip to Area on, Word Wrap undone with Ctrl+Z over Properties, saved)
$sampleTf = Join-Path $Out "sample_tframe"
$utfF = Join-Path $Out "ui_script_tframe.json"
$utf = Read-Json $utfF
$tfText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleTf "Child.SchDoc")))
$tfRec = ($tfText -split "\|RECORD=28\|")[1]
if ($tfRec) { $tfRec = ($tfRec -split [char]0)[0] }
$tframeOk = ($tfRec -match "ClipToRect=T") -and ($tfRec -match "WordWrap=T")
$sheetsOk = $sheetsOk -and ($utf.ok -eq $true) -and ($utf.steps_done -eq $utf.steps_total) -and $tframeOk; Note-Sheets 'install_test.ps1:486 $sheetsOk = $sheetsOk -and ($utf.ok -eq $true) -and ($utf.steps_done -eq $utf.steps_total) -and $tframeOk'
# owner 2026-11-07: text frame edited in place (F2, Ctrl+Enter, tick), resized by a handle, Alignment Left (no key = Centre, oracle A20261109T1123), saved
$sampleTfe = Join-Path $Out "sample_tfedit"
$utfeF = Join-Path $Out "ui_script_tfedit.json"
$utfe = Read-Json $utfeF
$tfeText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleTfe "Child.SchDoc")))
$tfeRec = ($tfeText -split "\|RECORD=28\|")[1]
if ($tfeRec) { $tfeRec = ($tfeRec -split [char]0)[0] }
$tfeditOk = ($tfeRec -match "Text=Edited~1second") -and ($tfeRec -match "Corner\.X=850") -and ($tfeRec -match "Location\.Y=280") -and ($tfeRec -match "Alignment=1")
$sheetsOk = $sheetsOk -and ($utfe.ok -eq $true) -and ($utfe.steps_done -eq $utfe.steps_total) -and $tfeditOk; Note-Sheets 'install_test.ps1:495 $sheetsOk = $sheetsOk -and ($utfe.ok -eq $true) -and ($utfe.steps_done -eq $utfe.steps_total) -and $tfeditOk'
# RUNBOOK §4g gap 2: Place › Text Frame (menu + P, F), two corners each, Esc, Undo offered, saved
$samplePf = Join-Path $Out "sample_placeframe"
$upfF = Join-Path $Out "ui_script_placeframe.json"
$upf = Read-Json $upfF
$pfText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePf "Child.SchDoc")))
$pfRecs = @(($pfText -split "\|RECORD=28\|") | Select-Object -Skip 1 | ForEach-Object { ($_ -split [char]0)[0] })
$pfA = @($pfRecs | Where-Object { ($_ -match "Location\.X=100\|") -and ($_ -match "Location\.Y=450\|") -and ($_ -match "Corner\.X=250\|") -and ($_ -match "Corner\.Y=500\|") -and ($_ -match "IsSolid=T\|") -and ($_ -match "Text=Type @ to refer to a designator") })
$pfB = @($pfRecs | Where-Object { ($_ -match "Location\.X=400\|") -and ($_ -match "Location\.Y=550\|") -and ($_ -match "Corner\.X=550\|") -and ($_ -match "Corner\.Y=600\|") })
$placeframeOk = ($pfRecs.Count -eq 3) -and ($pfA.Count -ge 1) -and ($pfB.Count -ge 1)
$sheetsOk = $sheetsOk -and ($upf.ok -eq $true) -and ($upf.steps_done -eq $upf.steps_total) -and $placeframeOk; Note-Sheets 'install_test.ps1:505 $sheetsOk = $sheetsOk -and ($upf.ok -eq $true) -and ($upf.steps_done -eq $upf.steps_total) -and $placeframeOk'
# RUNBOOK §4g gap 3: sheet Place › Drawing Tools (Rectangle menu, Ellipse / Line / Polygon / Arc P, D, x), saved
$sampleDt = Join-Path $Out "sample_drawtools"
$udtF = Join-Path $Out "ui_script_drawtools.json"
$udt = Read-Json $udtF
$dtText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleDt "Child.SchDoc")))
function Test-Rec($text, $rec, $keys) {
  foreach ($r in (($text -split [regex]::Escape($rec)) | Select-Object -Skip 1)) {
    $r = ($r -split [char]0)[0] + "|"
    $all = $true
    foreach ($k in $keys) { if (-not $r.Contains($k)) { $all = $false } }
    if ($all) { return $true }
  }
  return $false
}
$drawtoolsOk = (Test-Rec $dtText "|RECORD=14|" @("Location.X=100|", "Location.Y=450|", "Corner.X=200|", "Corner.Y=500|")) -and
  (Test-Rec $dtText "|RECORD=8|" @("Location.X=300|", "Location.Y=500|", "Radius=50|", "SecondaryRadius=30|")) -and
  (Test-Rec $dtText "|RECORD=6|" @("LocationCount=3|", "X1=400|", "Y2=600|", "X3=500|", "Y3=650|")) -and
  (Test-Rec $dtText "|RECORD=7|" @("LocationCount=3|", "IsSolid=T")) -and
  (Test-Rec $dtText "|RECORD=12|" @("Radius=40|", "StartAngle=0.000|", "EndAngle=90.000|"))
$sheetsOk = $sheetsOk -and ($udt.ok -eq $true) -and ($udt.steps_done -eq $udt.steps_total) -and $drawtoolsOk; Note-Sheets 'install_test.ps1:525 $sheetsOk = $sheetsOk -and ($udt.ok -eq $true) -and ($udt.steps_done -eq $udt.steps_total) -and $drawtoolsOk'
# RUNBOOK §4g gap 7: board clipboard – Ctrl+C / Ctrl+V / Ctrl+X / Edit › Copy / Paste of the free track, saved:
# 3 horizontal tracks of the sample track's shape (dx 370 mil) at y 600 / ~758 / ~797 mil
$sampleBc = Join-Path $Out "sample_boardclip"
$ubcF = Join-Path $Out "ui_script_boardclip.json"
$ubc = Read-Json $ubcF
$bcBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleBc "Demo.PcbDoc"))
$bcYs = New-Object System.Collections.Generic.HashSet[string]
for ($i = 0; $i -le $bcBytes.Length - 16; $i++) {
  $x1 = [BitConverter]::ToInt32($bcBytes, $i); $y1 = [BitConverter]::ToInt32($bcBytes, $i + 4)
  $x2 = [BitConverter]::ToInt32($bcBytes, $i + 8); $y2 = [BitConverter]::ToInt32($bcBytes, $i + 12)
  if (($x2 - $x1 -eq 3700000) -and ($y1 -eq $y2) -and ($y1 -gt 0) -and ($y1 -lt 200000000)) { [void]$bcYs.Add("$x1,$y1") }
}
$bcY = @($bcYs | ForEach-Object { [math]::Round([int]($_ -split ",")[1] / 10000) } | Sort-Object)
$boardclipOk = ($bcY.Count -eq 3) -and ($bcY[0] -eq 600) -and ([math]::Abs($bcY[1] - 758) -le 4) -and ([math]::Abs($bcY[2] - 797) -le 4)
$sheetsOk = $sheetsOk -and ($ubc.ok -eq $true) -and ($ubc.steps_done -eq $ubc.steps_total) -and $boardclipOk; Note-Sheets 'install_test.ps1:540 $sheetsOk = $sheetsOk -and ($ubc.ok -eq $true) -and ($ubc.steps_done -eq $ubc.steps_total) -and $boardclipOk'
# RUNBOOK §4g gap 8: board Place › Fill (menu + P, F), click-select, Ctrl+C / Ctrl+V, Delete, saved:
# both placed fills (corner1 x/y, corner2 x/y as consecutive i32, 1e-4 mil) are in the saved board
$samplePfl = Join-Path $Out "sample_placefill"
$upflF = Join-Path $Out "ui_script_placefill.json"
$upfl = Read-Json $upflF
$pflBytes = [System.IO.File]::ReadAllBytes((Join-Path $samplePfl "Demo.PcbDoc"))
# clicks land on the 0.1 mm grid: each placed fill within 0.1 mm (39370 units) of its target, the pasted-then-deleted
# copy (first corner ~447 mil) not stored
$pflHits = @{ "a" = 0; "b" = 0; "pasted" = 0 }
$pflWant = @{ "a" = @(250, 1000, 450, 1100); "b" = @(700, 1000, 800, 1100); "pasted" = @(447, 1000, 647, 1100) }
for ($i = 0; $i -le $pflBytes.Length - 16; $i++) {
  $q = @([BitConverter]::ToInt32($pflBytes, $i), [BitConverter]::ToInt32($pflBytes, $i + 4), [BitConverter]::ToInt32($pflBytes, $i + 8), [BitConverter]::ToInt32($pflBytes, $i + 12))
  foreach ($k in @("a", "b", "pasted")) {
    $w = $pflWant[$k]; $near = $true
    for ($j = 0; $j -lt 4; $j++) { if ([math]::Abs([long]$q[$j] - [long]$w[$j] * 10000) -gt 39370) { $near = $false; break } }
    if ($near) { $pflHits[$k]++ }
  }
}
$placefillOk = ($pflHits["a"] -eq 1) -and ($pflHits["b"] -eq 1) -and ($pflHits["pasted"] -eq 0)
$sheetsOk = $sheetsOk -and ($upfl.ok -eq $true) -and ($upfl.steps_done -eq $upfl.steps_total) -and $placefillOk; Note-Sheets 'install_test.ps1:560 $sheetsOk = $sheetsOk -and ($upfl.ok -eq $true) -and ($upfl.steps_done -eq $upfl.steps_total) -and $placefillO'
# RUNBOOK §4g gap 8: board Place › String (menu + P, S), click-select, Ctrl+C / Ctrl+V, Delete, saved: exactly two
# 8-bit "String" texts (string block u8 6 + "String") in the saved board
$samplePst = Join-Path $Out "sample_placestring"
$upstF = Join-Path $Out "ui_script_placestring.json"
$upst = Read-Json $upstF
$pstText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePst "Demo.PcbDoc")))
$placestringOk = ([regex]::Matches($pstText, [regex]::Escape([string][char]6 + "String"))).Count -eq 2
$sheetsOk = $sheetsOk -and ($upst.ok -eq $true) -and ($upst.steps_done -eq $upst.steps_total) -and $placestringOk; Note-Sheets 'install_test.ps1:568 $sheetsOk = $sheetsOk -and ($upst.ok -eq $true) -and ($upst.steps_done -eq $upst.steps_total) -and $placestrin'
# RUNBOOK §4g gap 8: board Place › Solid Region (menu + P, R), click-select, Ctrl+C / Ctrl+V, Delete, saved: the props
# "KIND=0|SUBPOLYINDEX=-1" 4 times (2 free regions x 2 region streams), corner (250,1100) mil stored as an i32 pair,
# the pasted-then-deleted copy (~644,1100) absent
$samplePrg = Join-Path $Out "sample_placeregion"
$uprgF = Join-Path $Out "ui_script_placeregion.json"
$uprg = Read-Json $uprgF
$prgBytes = [System.IO.File]::ReadAllBytes((Join-Path $samplePrg "Demo.PcbDoc"))
$prgText = [System.Text.Encoding]::GetEncoding(28591).GetString($prgBytes)
$prgProps = ([regex]::Matches($prgText, [regex]::Escape("KIND=0|SUBPOLYINDEX=-1"))).Count
$prgHits = @{ "a" = 0; "pasted" = 0 }
$prgWant = @{ "a" = @(250, 1100); "pasted" = @(644, 1100) }
for ($i = 0; $i -le $prgBytes.Length - 8; $i++) {
  $qx = [long][BitConverter]::ToInt32($prgBytes, $i); $qy = [long][BitConverter]::ToInt32($prgBytes, $i + 4)
  foreach ($kk in @("a", "pasted")) {
    $w = $prgWant[$kk]
    if (([math]::Abs($qx - [long]$w[0] * 10000) -le 39370) -and ([math]::Abs($qy - [long]$w[1] * 10000) -le 39370)) { $prgHits[$kk]++ }
  }
}
# 4 = the two regions in both region streams, + 1 = the sample's board region record (Q-043) carries the same props
$placeregionOk = ($prgProps -eq 5) -and ($prgHits["a"] -ge 1) -and ($prgHits["pasted"] -eq 0)
$sheetsOk = $sheetsOk -and ($uprg.ok -eq $true) -and ($uprg.steps_done -eq $uprg.steps_total) -and $placeregionOk; Note-Sheets 'install_test.ps1:589 $sheetsOk = $sheetsOk -and ($uprg.ok -eq $true) -and ($uprg.steps_done -eq $uprg.steps_total) -and $placeregio'
# Q-236 step 2 (D-129): the editor beta notice once per project session (Messages row + canvas Dismiss), ui-script only
$uebeta = Read-Json (Join-Path $Out "ui_script_editorbeta.json")
$sheetsOk = $sheetsOk -and ($uebeta.ok -eq $true) -and ($uebeta.steps_done -eq $uebeta.steps_total); Note-Sheets ('install_test.ps1 Q-236 editorbeta: ui-script ok ' + $uebeta.ok + ' steps ' + $uebeta.steps_done + '/' + $uebeta.steps_total)
# Q-310 step 3: the beta notice in a narrow window, ui-script only
$ubnar = Read-Json (Join-Path $Out "ui_script_betanarrow.json")
$sheetsOk = $sheetsOk -and ($ubnar.ok -eq $true) -and ($ubnar.steps_done -eq $ubnar.steps_total); Note-Sheets ('install_test.ps1 Q-310 betanarrow: ui-script ok ' + $ubnar.ok + ' steps ' + $ubnar.steps_done + '/' + $ubnar.steps_total)
# Q-143 Properties › Kind Cavity + Cavity Height 0.254mm: the region saved as KIND=4 with CAVITYHEIGHT=10mil in both
# region streams (Regions6 + ShapeBasedRegions6), RefEDA 26 measured (refeda-session Item 6h)
$sampleCav = Join-Path $Out "sample_cavity"
$ucav = Read-Json (Join-Path $Out "ui_script_cavity.json")
$cavText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleCav "Demo.PcbDoc")))
$cavKind = ([regex]::Matches($cavText, [regex]::Escape("|KIND=4|"))).Count
$cavHeight = ([regex]::Matches($cavText, [regex]::Escape("|CAVITYHEIGHT=10mil"))).Count
$cavityOk = ($cavKind -eq 2) -and ($cavHeight -eq 2)
$sheetsOk = $sheetsOk -and ($ucav.ok -eq $true) -and ($ucav.steps_done -eq $ucav.steps_total) -and $cavityOk; Note-Sheets ('install_test.ps1 Q-143 cavity: KIND=4 x' + $cavKind + ', CAVITYHEIGHT=10mil x' + $cavHeight + ' (want 2 / 2), ui-script ok ' + $ucav.ok)
# RUNBOOK §4g gap 8: board Place › Polygon Pour (menu + P, G), poured at once, click-select, Repour Selected, saved:
# 3 Polygons6 records, names "<net>_L01_P000" + "NONET_L01_P000", "SUBPOLYINDEX=0" at least 4 times
$samplePpl = Join-Path $Out "sample_placepolygon"
$upplF = Join-Path $Out "ui_script_placepolygon.json"
$uppl = Read-Json $upplF
$pplText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePpl "Demo.PcbDoc")))
$pplPolys = ([regex]::Matches($pplText, [regex]::Escape("POLYGONTYPE=Polygon"))).Count
$pplNames = ([regex]::Matches($pplText, [regex]::Escape("_L01_P000|"))).Count
$pplNonet = $pplText.Contains("NAME=NONET_L01_P000|")
$pplSub = ([regex]::Matches($pplText, [regex]::Escape("SUBPOLYINDEX=0"))).Count
$placepolygonOk = ($pplPolys -eq 3) -and ($pplNames -eq 2) -and $pplNonet -and ($pplSub -ge 4)
$sheetsOk = $sheetsOk -and ($uppl.ok -eq $true) -and ($uppl.steps_done -eq $uppl.steps_total) -and $placepolygonOk; Note-Sheets 'install_test.ps1:601 $sheetsOk = $sheetsOk -and ($uppl.ok -eq $true) -and ($uppl.steps_done -eq $uppl.steps_total) -and $placepolyg'
# QUEUE Q-043 (spec 3.2 / 4.1): the pour placed by each script is the second Polygons6 record of its saved board.
# pouredit: 5 corners (VX5 = the repeated first one, no VX6), ONE arc edge (KIND4=1, Incurvate on the left edge), the
# bottom edge moved to y = 6.7 mm (263.7795 mil), the corner of the broken top edge at (13.3, 21.6) mm.
# pourprops: the keys typed in Properties - NAME, REMOVEDEAD, REMOVENECKS + NECKWIDTHTHRESHOLD (0.2 mm typed, then Q-099
# Obey Rules: the Width rule's 10 mil + NECKWIDTHFROMRULE=TRUE), POUROVER=FALSE + POUROVERSTYLE=0 (Q-121: Don't Pour
# Over Same Net Objects, the value measured in RefEDA, N-051),
# REMOVEISLANDSBYAREA + AREATHRESHOLD (0.5 mm2), ARCRESOLUTION (0.02 mm), the first corner's X = 5 mm, net index 2
# (DP_P, given back by Assign Net + a click on the pad), TRACKWIDTH 10 mil (typed while the pour was hatched),
# HATCHSTYLE Solid and SHELVED FALSE (hatched / outline only and Shelve taken back),
# IGNOREVIOLATIONS, LOCKED (the key sits before POLYGONTYPE: counted in the file), no AUTONAME (Auto Naming off).
function Get-Q43Pours([string]$folder) {
  $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out $folder) "Demo.PcbDoc")))
  return @([regex]::Matches($t, "POLYGONTYPE=Polygon[^\x00]*") | ForEach-Object { $_.Value + "|" })
}
# pourmodes: one pour per corner mode after the sample's own - corners / arc edges of each: 45 (5 / 0), 45 with arc
# (6 / 1), 90 (4 / 0), 90 with arc (5 / 1), Any Angle (3 / 0), the triangle left of the refused bow tie (3 / 0), the
# pour of Q-099 (5 / 0)
$upm = Read-Json (Join-Path $Out "ui_script_pourmodes.json")
$pmPours = @(Get-Q43Pours "sample_pourmodes")
$pmShape = @($pmPours | Select-Object -Skip 1 | ForEach-Object { "$(([regex]::Matches($_, '\|VX\d+=')).Count - 1)/$(([regex]::Matches($_, '\|KIND\d+=1(?=\|)')).Count)" }) -join ","
# Q-099: the eighth pour (Any Angle) - corner 2 pulled onto x = 34 mm by the alignment guide (the click was at 34.15 mm),
# corner 3 placed with Ctrl at (26.03, 26.07) mm (not snapped: off the 0.1 mm grid), corner 4 placed by Enter at (26, 23) mm
$pm8Ok = $false
if ($pmPours.Count -eq 8) {
  $pm8 = @{}
  foreach ($m in [regex]::Matches($pmPours[7], "\|(V[XY]\d)=([-0-9.]+)mil")) { $pm8[$m.Groups[1].Value] = $m.Groups[2].Value }
  $pm8x3 = [double]::Parse([string]$pm8["VX3"], [System.Globalization.CultureInfo]::InvariantCulture)
  $pm8y3 = [double]::Parse([string]$pm8["VY3"], [System.Globalization.CultureInfo]::InvariantCulture)
  $pm8Ok = ($pm8["VX2"] -eq "1338.5827") -and ($pm8["VY2"] -eq "1023.622") -and ([Math]::Abs($pm8x3 - 1024.8031) -lt 0.2) -and ([Math]::Abs($pm8y3 - 1026.378) -lt 0.2) -and ([Math]::Abs($pm8x3 - 1023.622) -gt 0.3) -and ([Math]::Abs($pm8y3 - 1023.622) -gt 0.3) -and ($pm8["VX4"] -eq "1023.622") -and ($pm8["VY4"] -eq "905.5118")
}
$pourmodesOk = ($pmPours.Count -eq 8) -and ($pmShape -eq "5/0,6/1,4/0,5/1,3/0,3/0,5/0") -and $pm8Ok
$sheetsOk = $sheetsOk -and ($upm.ok -eq $true) -and ($upm.steps_done -eq $upm.steps_total) -and $pourmodesOk; Note-Sheets 'install_test.ps1 Q-043 pourmodesOk'
$upe = Read-Json (Join-Path $Out "ui_script_pouredit.json")
$pePours = @(Get-Q43Pours "sample_pouredit")
$poureditOk = $false
if ($pePours.Count -eq 2) {
  $peRec = $pePours[1]
  $peArcs = ([regex]::Matches($peRec, "\|KIND\d+=1(?=\|)")).Count
  $poureditOk = ($peArcs -eq 1) -and $peRec.Contains("|KIND4=1|") -and $peRec.Contains("|VX5=") -and (-not $peRec.Contains("|VX6=")) -and $peRec.Contains("|VY0=263.7795mil|") -and $peRec.Contains("|VX3=523.622mil|VY3=850.3937mil|") -and $peRec.Contains("|VX4=244.0945mil|")
}
$sheetsOk = $sheetsOk -and ($upe.ok -eq $true) -and ($upe.steps_done -eq $upe.steps_total) -and $poureditOk; Note-Sheets 'install_test.ps1 Q-043 poureditOk'
$upp = Read-Json (Join-Path $Out "ui_script_pourprops.json")
$ppPours = @(Get-Q43Pours "sample_pourprops")
$pourpropsOk = $false
if ($ppPours.Count -eq 2) {
  $ppRec = $ppPours[1]
  $pourpropsOk = $true
  foreach ($k in @("|NAME=MY_POUR|", "|REMOVEDEAD=FALSE|", "|REMOVENECKS=TRUE|", "|NECKWIDTHTHRESHOLD=10mil|NECKWIDTHFROMRULE=TRUE|POUROVERSTYLE=0|", "|POUROVER=FALSE|", "|REMOVEISLANDSBYAREA=TRUE|", "|AREATHRESHOLD=77500155000.000000|", "|ARCRESOLUTION=0.7874mil|", "|VX0=196.8504mil|", "|NET=2|", "|TRACKWIDTH=10mil|", "|HATCHSTYLE=Solid|", "|SHELVED=FALSE|", "|IGNOREVIOLATIONS=TRUE|")) {
    if (-not $ppRec.Contains($k)) { $pourpropsOk = $false }
  }
  $ppFile = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pourprops") "Demo.PcbDoc")))
  $ppLocked = ([regex]::Matches($ppFile, [regex]::Escape("|LOCKED=TRUE|POLYGONOUTLINE="))).Count
  $ppAuto = ([regex]::Matches($ppFile, [regex]::Escape("AUTONAME="))).Count
  if (($ppLocked -ne 1) -or ($ppAuto -ne 0)) { $pourpropsOk = $false }
}
$sheetsOk = $sheetsOk -and ($upp.ok -eq $true) -and ($upp.steps_done -eq $upp.steps_total) -and $pourpropsOk; Note-Sheets 'install_test.ps1 Q-043 pourpropsOk'
# QUEUE Q-023 pourmgr: the GND pour copied + pasted (GND_BOTTOM_1), the manager put the copy first in the pour order
# (POURINDEX 0 / 1), locked the copy, set Ignore Violations on both and gave the source Auto Naming (GND_L02_P000,
# AUTONAME=TRUE); whole records (LOCKED sits before POLYGONTYPE)
$upg = Read-Json (Join-Path $Out "ui_script_pourmgr.json")
$pgText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pourmgr") "Demo.PcbDoc")))
$pgRecs = @([regex]::Matches($pgText, "[^\x00]*POLYGONTYPE=Polygon[^\x00]*") | ForEach-Object { $_.Value + "|" })
$pgCopy = @($pgRecs | Where-Object { $_.Contains("|NAME=GND_BOTTOM_1|") })
$pgSrc = @($pgRecs | Where-Object { $_.Contains("|NAME=GND_L02_P000|") })
$pourmgrOk = $false
if (($pgRecs.Count -eq 2) -and ($pgCopy.Count -eq 1) -and ($pgSrc.Count -eq 1)) {
  $pourmgrOk = $pgCopy[0].Contains("|POURINDEX=0|") -and $pgCopy[0].Contains("|LOCKED=TRUE|") -and $pgCopy[0].Contains("|IGNOREVIOLATIONS=TRUE|") -and $pgSrc[0].Contains("|POURINDEX=1|") -and $pgSrc[0].Contains("|IGNOREVIOLATIONS=TRUE|") -and $pgSrc[0].Contains("|AUTONAME=TRUE|") -and (-not $pgSrc[0].Contains("|LOCKED=TRUE|"))
}
$sheetsOk = $sheetsOk -and ($upg.ok -eq $true) -and ($upg.steps_done -eq $upg.steps_total) -and $pourmgrOk; Note-Sheets 'install_test.ps1 Q-023 pourmgrOk'
# QUEUE Q-043 (spec 5): the board record of the saved board holds the edited shape - the redefined corners (6.5, 2)
# and (38, 2) mm, the corner dragged to (39, 29) mm, ONE arc edge (Mitre to Arc on the corner (6.5, 28)), 5 corners
function Get-Q43BoardRecord([string]$path) {
  if (-not (Test-Path $path)) { return "" }
  $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($path))
  $m = [regex]::Match($t, "KIND=Protel_Advanced_PCB[^\x00]*")
  if ($m.Success) { return $m.Value + "|" } else { return "" }
}
$ubsh = Read-Json (Join-Path $Out "ui_script_boardshape.json")
$bshRec = Get-Q43BoardRecord (Join-Path (Join-Path $Out "sample_boardshape") "Demo.PcbDoc")
$bshArcs = ([regex]::Matches($bshRec, "\|KIND\d+=1(?=\|)")).Count
$boardshapeOk = $bshRec.Contains("|VX0=255.9055mil|VY0=78.7402mil|") -and $bshRec.Contains("|VX1=1496.063mil|VY1=78.7402mil|") -and $bshRec.Contains("|VX2=1535.4331mil|VY2=1141.7323mil|") -and ($bshArcs -eq 1) -and $bshRec.Contains("|VX5=") -and (-not $bshRec.Contains("|VX6="))
$sheetsOk = $sheetsOk -and ($ubsh.ok -eq $true) -and ($ubsh.steps_done -eq $ubsh.steps_total) -and $boardshapeOk; Note-Sheets 'install_test.ps1 Q-043 boardshapeOk'
# RUNBOOK §4g gap 16: Selection Filter in Properties + Active Bar pop-up, board + sheet (steps only)
$sampleSf = Join-Path $Out "sample_selfilter"
$usfF = Join-Path $Out "ui_script_selfilter.json"
$usf = Read-Json $usfF
$sheetsOk = $sheetsOk -and ($usf.ok -eq $true) -and ($usf.steps_done -eq $usf.steps_total); Note-Sheets 'install_test.ps1:688 $sheetsOk = $sheetsOk -and ($usf.ok -eq $true) -and ($usf.steps_done -eq $usf.steps_total)'
# QUEUE Q-025: Find Similar Objects + post-selection filter + Bring To Front – R1 (RECORD=1) is saved after the directive
# (RECORD=43); the Selection Filter kept across a restart (Wires off after run 1)
$ufsim = Read-Json (Join-Path $Out "ui_script_findsim.json")
$fsText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_findsim") "Child.SchDoc")))
$findsimOk = ($fsText.IndexOf("|RECORD=43|") -gt 0) -and ($fsText.IndexOf("|RECORD=1|") -gt $fsText.IndexOf("|RECORD=43|"))
$usp1 = Read-Json (Join-Path $Out "ui_script_selpersist1.json")
$usp2 = Read-Json (Join-Path $Out "ui_script_selpersist2.json")
$selpersistOk = $false
try { $selpersistOk = @((Get-Content -Raw (Join-Path $Out "selpersist_after1.json") | ConvertFrom-Json).sheet_off) -contains "Wires" } catch { $selpersistOk = $false }
Write-Host "Q-025 findsim $findsimOk selpersist $selpersistOk"
$sheetsOk = $sheetsOk -and $findsimOk -and $selpersistOk
foreach ($u in @($ufsim, $usp1, $usp2)) { $sheetsOk = $sheetsOk -and ($u.ok -eq $true) -and ($u.steps_done -eq $u.steps_total) }
Note-Sheets 'install_test.ps1 Q-025 findsim / selpersist1 / selpersist2'
# QUEUE Q-026: two board strings and two sheet text strings edited together in Properties – both saved with the new text
$ump = Read-Json (Join-Path $Out "ui_script_multiprops.json")
$mpPcb = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_multiprops") "Demo.PcbDoc")))
$mpSch = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_multiprops") "Top.SchDoc")))
$mpN7 = ([regex]::Matches($mpPcb, "MULTI-7")).Count
$mpNS = ([regex]::Matches($mpSch, "MULTI-S")).Count
$multipropsOk = ($mpN7 -eq 2) -and ($mpNS -eq 2)
Write-Host "Q-026 multiprops $multipropsOk $mpN7 $mpNS"
$sheetsOk = $sheetsOk -and $multipropsOk -and ($ump.ok -eq $true) -and ($ump.steps_done -eq $ump.steps_total); Note-Sheets 'install_test.ps1 Q-026 multiprops'
# RUNBOOK §4g gap 17: Tab pauses board Place › String, Properties edits the string being placed, saved REV-C
$samplePt = Join-Path $Out "sample_placetab"
$uptF = Join-Path $Out "ui_script_placetab.json"
$upt = Read-Json $uptF
$ptText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePt "Demo.PcbDoc"))).Contains("REV-C")
$sheetsOk = $sheetsOk -and ($upt.ok -eq $true) -and ($upt.steps_done -eq $upt.steps_total) -and $ptText; Note-Sheets 'install_test.ps1:716 $sheetsOk = $sheetsOk -and ($upt.ok -eq $true) -and ($upt.steps_done -eq $upt.steps_total) -and $ptText'
# RUNBOOK §4g gap 17 slice 3: Tab pauses board Place › Via / Place › Line; saved via 1.2 / 0.6 mm and track 0.5 mm
$samplePtb = Join-Path $Out "sample_placetabb"
$uptbF = Join-Path $Out "ui_script_placetabb.json"
$uptb = Read-Json $uptbF
$ptb = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtb "Demo.PcbDoc")))
$ptbOk = ($ptb.Contains((Get-I32Pattern @(10000000, 4015748, 472441, 236220)))) -and ($ptb.Contains((Get-I32Pattern @(2992126, 2992126, 7007874, 2992126, 196850))))
$sheetsOk = $sheetsOk -and ($uptb.ok -eq $true) -and ($uptb.steps_done -eq $uptb.steps_total) -and $ptbOk; Note-Sheets 'install_test.ps1:723 $sheetsOk = $sheetsOk -and ($uptb.ok -eq $true) -and ($uptb.steps_done -eq $uptb.steps_total) -and $ptbOk'
# RUNBOOK §4g gap 17 slice 5: Tab pauses board Place › Arc / Fill; saved arc width 0.4 mm, arc + fill on Mechanical 16 (72)
$samplePts = Join-Path $Out "sample_placetabs"
$uptsF = Join-Path $Out "ui_script_placetabs.json"
$upts5 = Read-Json $uptsF
$pts5 = [System.IO.File]::ReadAllBytes((Join-Path $samplePts "Demo.PcbDoc"))
$pts5s = [System.Text.Encoding]::GetEncoding(28591).GetString($pts5)
$pa5 = $pts5s.IndexOf((Get-I32Pattern @(9842520, 7874016, 1968504)), [System.StringComparison]::Ordinal)
$pf5 = $pts5s.IndexOf((Get-I32Pattern @(1968504, 7874016, 3937008, 9842520)), [System.StringComparison]::Ordinal)
$ptsOk = ($pa5 -gt 13) -and ($pts5[$pa5 - 13] -eq 72) -and ([System.BitConverter]::ToInt32($pts5, $pa5 + 28) -eq 157480) -and ($pf5 -gt 13) -and ($pts5[$pf5 - 13] -eq 72)
$sheetsOk = $sheetsOk -and ($upts5.ok -eq $true) -and ($upts5.steps_done -eq $upts5.steps_total) -and $ptsOk; Note-Sheets 'install_test.ps1:733 $sheetsOk = $sheetsOk -and ($upts5.ok -eq $true) -and ($upts5.steps_done -eq $upts5.steps_total) -and $ptsOk'
# RUNBOOK §4g gap 17 slice 8: Space / X turn and mirror the part on the cursor during Place › Part; saved part at
# 150,150 with Orientation=1 and IsMirrored=T
$samplePk = Join-Path $Out "sample_partkeys"
$upkF = Join-Path $Out "ui_script_partkeys.json"
$upk = Read-Json $upkF
$pk = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePk "Child.SchDoc")))
$pkOk = $pk -match '\|RECORD=1\|(?=[^\x00]*Location\.X=150(\||\x00|$))(?=[^\x00]*Location\.Y=150(\||\x00|$))(?=[^\x00]*Orientation=1(\||\x00|$))[^\x00]*IsMirrored=T(\||\x00|$)'
$sheetsOk = $sheetsOk -and ($upk.ok -eq $true) -and ($upk.steps_done -eq $upk.steps_total) -and $pkOk; Note-Sheets 'install_test.ps1:741 $sheetsOk = $sheetsOk -and ($upk.ok -eq $true) -and ($upk.steps_done -eq $upk.steps_total) -and $pkOk'
# Q-364: a part turned 180° keeps its designator readable - saved part at 150,150 with Orientation=2, no designator at 180/270, the new one level at its automatic place, the top left corner of the body (Q-466)
$upu = Read-Json (Join-Path $Out "ui_script_partupright.json")
$pu = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_partupright") "Child.SchDoc")))
$puPart = $pu -match '\|RECORD=1\|(?=[^\x00]*Location\.X=150(\||\x00|$))(?=[^\x00]*Location\.Y=150(\||\x00|$))[^\x00]*Orientation=2(\||\x00|$)'
$puDesig = @([regex]::Matches($pu, '\|RECORD=34\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
# RES has no Comment in the library: the placed part has a visible one with its name, a row (100 mil) under the body
$puCmt = @([regex]::Matches($pu, '\|RECORD=41\|[^\x00]*') | ForEach-Object { $_.Value + '|' } | Where-Object { $_.Contains('|Text=RES|Name=Comment|') })
$puCmtOk = ($puCmt.Count -eq 1) -and $puCmt[0].Contains('|Location.X=140|Location.Y=136|') -and -not $puCmt[0].Contains('IsHidden=')
$puOk = $puPart -and $puCmtOk -and ($puDesig.Count -ge 2) -and -not (@($puDesig | Where-Object { $_.Contains('Orientation=2|') -or $_.Contains('Orientation=3|') }).Count) -and (@($puDesig | Where-Object { $_.Contains('Location.X=140|') -and $_.Contains('Location.Y=154|') -and -not $_.Contains('Justification=') }).Count -ge 1)
$sheetsOk = $sheetsOk -and ($upu.ok -eq $true) -and ($upu.steps_done -eq $upu.steps_total) -and $puOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($upu.ok -eq $true) -and ($upu.steps_done -eq $upu.steps_total) -and $puOk'
# RUNBOOK §4g gap 17 slice 7: Tab pauses sheet Place › Drawing Tools › Rectangle / Line and Place › Bus Entry; saved
# Large unfilled rectangle, Medium line, bus entry turned to 90
$samplePtd = Join-Path $Out "sample_placetabd"
$uptdF = Join-Path $Out "ui_script_placetabd.json"
$uptd = Read-Json $uptdF
$ptd = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtd "Child.SchDoc")))
$ptdRect = $ptd -match '\|RECORD=14\|(?=[^\x00]*Location\.X=150\|)(?=[^\x00]*Location\.Y=120\|)(?=[^\x00]*Corner\.X=190(\||\x00|$))(?=[^\x00]*Corner\.Y=150(\||\x00|$))(?=[^\x00]*LineWidth=3(\||\x00|$))(?:(?!IsSolid)[^\x00])*(\x00|$)'
$ptdLine = $ptd -match '\|RECORD=6\|(?=[^\x00]*LineWidth=2\|)[^\x00]*\|X1=150\|Y1=250\|X2=190\|Y2=250(\||\x00|$)'
$ptdEntry = $ptd -match '\|RECORD=37\|(?=[^\x00]*Location\.X=250\|)(?=[^\x00]*Location\.Y=150\|)(?=[^\x00]*Corner\.X=240(\||\x00|$))[^\x00]*Corner\.Y=160(\||\x00|$)'
$ptdOk = $ptdRect -and $ptdLine -and $ptdEntry
$sheetsOk = $sheetsOk -and ($uptd.ok -eq $true) -and ($uptd.steps_done -eq $uptd.steps_total) -and $ptdOk; Note-Sheets 'install_test.ps1:752 $sheetsOk = $sheetsOk -and ($uptd.ok -eq $true) -and ($uptd.steps_done -eq $uptd.steps_total) -and $ptdOk'
# RUNBOOK §4g gap 17 slice 6: Tab pauses sheet Place › Wire / Bus / Sheet Symbol / Text Frame; saved Large wire,
# Smallest bus (no LineWidth key), Power1 / Power2 (+ .SchDoc), text frame Note A
$samplePtw = Join-Path $Out "sample_placetabw"
$uptwF = Join-Path $Out "ui_script_placetabw.json"
$uptw = Read-Json $uptwF
$ptw = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtw "Child.SchDoc")))
$ptwWire = $ptw -match '\|RECORD=27\|(?=[^\x00]*LineWidth=3\|)[^\x00]*\|X1=150\|Y1=150\|X2=190\|Y2=150(\||\x00|$)'
$ptwBus = $ptw -match '\|RECORD=26\|(?:(?!LineWidth=)[^\x00])*\|X1=150\|Y1=250\|X2=190\|Y2=250(?:(?!LineWidth=)[^\x00])*(\x00|$)'
$ptwNames = ($ptw -match '\|Text=Power1[|\x00]') -and ($ptw -match '\|Text=Power2[|\x00]') -and ($ptw -match '\|Text=Power1\.SchDoc[|\x00]') -and ($ptw -match '\|Text=Power2\.SchDoc[|\x00]')
$ptwFrame = $ptw -match '\|RECORD=28\|[^\x00]*Text=Note A[|\x00]'
$ptwOk = $ptwWire -and $ptwBus -and $ptwNames -and $ptwFrame
$sheetsOk = $sheetsOk -and ($uptw.ok -eq $true) -and ($uptw.steps_done -eq $uptw.steps_total) -and $ptwOk; Note-Sheets 'install_test.ps1:764 $sheetsOk = $sheetsOk -and ($uptw.ok -eq $true) -and ($uptw.steps_done -eq $uptw.steps_total) -and $ptwOk'
# RUNBOOK §4g gap 17 slice 4: Tab pauses sheet Place › Part; saved designators R7 / R8 (counted up)
$samplePtp = Join-Path $Out "sample_placetabp"
$uptpF = Join-Path $Out "ui_script_placetabp.json"
$uptp = Read-Json $uptpF
$ptp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtp "Child.SchDoc")))
$ptpOk = ($ptp -match '\|Text=R7[|\x00]') -and ($ptp -match '\|Text=R8[|\x00]')
$sheetsOk = $sheetsOk -and ($uptp.ok -eq $true) -and ($uptp.steps_done -eq $uptp.steps_total) -and $ptpOk; Note-Sheets 'install_test.ps1:771 $sheetsOk = $sheetsOk -and ($uptp.ok -eq $true) -and ($uptp.steps_done -eq $uptp.steps_total) -and $ptpOk'
# RUNBOOK §4g gap 17 slice 2: Tab pauses sheet Place › Net Label / Power Port; D0 / D1 / 3V3 in the saved sheet
$samplePts = Join-Path $Out "sample_placetabsch"
$uptsF = Join-Path $Out "ui_script_placetabsch.json"
$upts = Read-Json $uptsF
$ptsText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePts "Child.SchDoc")))
$ptsOk = ($ptsText -match "\|Text=D0[|\x00]") -and ($ptsText -match "\|Text=D1[|\x00]") -and ($ptsText -match "\|Text=3V3[|\x00]")
$sheetsOk = $sheetsOk -and ($upts.ok -eq $true) -and ($upts.steps_done -eq $upts.steps_total) -and $ptsOk; Note-Sheets 'install_test.ps1:778 $sheetsOk = $sheetsOk -and ($upts.ok -eq $true) -and ($upts.steps_done -eq $upts.steps_total) -and $ptsOk'
# QUEUE Q-010 (gap 17, the remaining tools): one junction + one No ERC marker (Suppress All off) placed after the paused
# clicks (the sample has one of each), one vertical linear dimension on the board
$samplePtj = Join-Path $Out "sample_placetabj"
$uptjF = Join-Path $Out "ui_script_placetabj.json"
$uptj = Read-Json $uptjF
$ptjText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtj "Child.SchDoc")))
$ptjRecs = @([regex]::Matches($ptjText, '\|RECORD=(?:29|22)\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
$ptjJ = @($ptjRecs | Where-Object { $_.StartsWith('|RECORD=29|') })
$ptjJNew = @($ptjJ | Where-Object { $_.Contains('|Location.X=150|Location.Y=150|') })
$ptjE = @($ptjRecs | Where-Object { $_.StartsWith('|RECORD=22|') })
$ptjENew = @($ptjE | Where-Object { $_.Contains('|Location.X=250|Location.Y=150|') -and -not $_.Contains('SuppressAll') -and $_.Contains('|Symbol=Thin Cross|') })
$ptjBoard = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtj "Demo.PcbDoc")))
$ptjDims = ([regex]::Matches($ptjBoard, [regex]::Escape("|DIMENSIONKIND=1|"))).Count
$ptjVert = ([regex]::Matches($ptjBoard, [regex]::Escape("|TEXT1ANGLE= 9.00000000000000E+0001|"))).Count
$placetabjOk = ($ptjJ.Count -eq 2) -and ($ptjJNew.Count -eq 1) -and ($ptjE.Count -eq 2) -and ($ptjENew.Count -eq 1) -and ($ptjDims -eq 1) -and ($ptjVert -eq 1)
$sheetsOk = $sheetsOk -and ($uptj.ok -eq $true) -and ($uptj.steps_done -eq $uptj.steps_total) -and $placetabjOk; Note-Sheets 'install_test.ps1:794 $sheetsOk = $sheetsOk -and ($uptj.ok -eq $true) -and ($uptj.steps_done -eq $uptj.steps_total) -and $placetabjO'
# QUEUE Q-010 (library editors): pins A1 / A2 with length 20 (x 10 mil), no A3, the Medium (2) line, the unfilled
# rectangle, footprint pad P5
$samplePtl = Join-Path $Out "sample_placetabl"
$uptlF = Join-Path $Out "ui_script_placetabl.json"
$uptl = Read-Json $uptlF
$ptlText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtl "Sample.SchLib")))
$ptlA1 = [string][char]0x14 + [char]0 + [char]0 + [char]0 + [char]0xE2 + [char]0xFF + [char]0 + [char]0 + [char]0 + [char]0 + [char]2 + 'A1' + [char]2 + 'A1'
$ptlA2 = [string][char]0x14 + [char]0 + [char]0 + [char]0 + [char]0xC4 + [char]0xFF + [char]0 + [char]0 + [char]0 + [char]0 + [char]2 + 'A2' + [char]2 + 'A2'
$ptlRecs = @([regex]::Matches($ptlText, '\|RECORD=1[34]\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
$ptlLine = @($ptlRecs | Where-Object { $_.StartsWith('|RECORD=13|') -and $_.Contains('|LineWidth=2|') })
$ptlRect = @($ptlRecs | Where-Object { $_.StartsWith('|RECORD=14|') -and $_.Contains('|Location.X=30|') -and -not $_.ToUpper().Contains('ISSOLID') })
$ptlBody = @($ptlRecs | Where-Object { $_.ToUpper().Contains('|ISNOTACCESIBLE=T|') }) # Q-452: both drawn graphics are the body of the symbol
$ptlPad = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePtl "Sample.PcbLib")))
$placetablOk = $ptlText.Contains($ptlA1) -and $ptlText.Contains($ptlA2) -and -not $ptlText.Contains([string][char]2 + 'A3') -and ($ptlLine.Count -eq 1) -and ($ptlRect.Count -eq 1) -and ($ptlBody.Count -eq 2) -and $ptlPad.Contains([string][char]2 + 'P5' + [char]1)
$sheetsOk = $sheetsOk -and ($uptl.ok -eq $true) -and ($uptl.steps_done -eq $uptl.steps_total) -and $placetablOk; Note-Sheets 'install_test.ps1:808 $sheetsOk = $sheetsOk -and ($uptl.ok -eq $true) -and ($uptl.steps_done -eq $uptl.steps_total) -and $placetablO'
# QUEUE Q-010: placement defaults survive a restart – placement.json after the first run holds SIG7, the second run
# showed it, placed net label SIG7 (saved) and stored the counted-up SIG8
$samplePdf = Join-Path $Out "sample_placedef"
$updsF = Join-Path $Out "ui_script_placedefsave.json"
$updlF = Join-Path $Out "ui_script_placedefload.json"
$upds = Read-Json $updsF
$updl = Read-Json $updlF
$pdfAfter = Join-Path $Out "placedef_after_save.json"
$pdfCfg = Join-Path (Join-Path $Out "placedef_cfg") "placement.json"
$pdfSaved = (Test-Path $pdfAfter) -and ((Get-Content -Raw $pdfAfter | ConvertFrom-Json).sheet.net_label -eq 'SIG7')
$pdfStored = (Test-Path $pdfCfg) -and ((Get-Content -Raw $pdfCfg | ConvertFrom-Json).sheet.net_label -eq 'SIG8')
$pdfText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePdf "Child.SchDoc")))
$pdfLabel = $pdfText -match '\|RECORD=25\|[^\x00]*\|Text=SIG7[|\x00]'
$placedefOk = $pdfSaved -and $pdfStored -and $pdfLabel -and ($upds.ok -eq $true) -and ($upds.steps_done -eq $upds.steps_total) -and ($updl.ok -eq $true) -and ($updl.steps_done -eq $updl.steps_total)
$sheetsOk = $sheetsOk -and $placedefOk; Note-Sheets 'install_test.ps1:823 $sheetsOk = $sheetsOk -and $placedefOk'
Write-Host "Q-010 placetabj $placetabjOk placetabl $placetablOk placedef $placedefOk"
# QUEUE Q-011: File › New › Project… wrote sample_newproj\Alpha\Alpha.PrjPcb (empty [Design] project, no documents) and
# remembered the location (sample_newproj) in new_project_location.txt
$unpF = Join-Path $Out "ui_script_newproj.json"
$unp = Read-Json $unpF
$npFile = Join-Path (Join-Path (Join-Path $Out "sample_newproj") "Alpha") "Alpha.PrjPcb"
$npLoc = Join-Path (Join-Path $Out "newproj_cfg") "new_project_location.txt"
$npText = if (Test-Path $npFile) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($npFile)) } else { "" }
$npHead = $npText.StartsWith("[Design]`r`n")
$npEmpty = (-not $npText.Contains("[Document")) -and $npText.EndsWith("`r`n[Configuration1]`r`nName=`r`n")
$npRemembered = (Test-Path $npLoc) -and (@($script:stepOuts | ForEach-Object { [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($_, "sample_newproj")).TrimEnd('\') }) -contains [System.IO.Path]::GetFullPath((Get-Content -Raw $npLoc).Trim()).TrimEnd('\'))
$newprojOk = $npHead -and $npEmpty -and $npRemembered -and ($unp.ok -eq $true) -and ($unp.steps_done -eq $unp.steps_total)
$sheetsOk = $sheetsOk -and $newprojOk; Note-Sheets 'install_test.ps1:836 $sheetsOk = $sheetsOk -and $newprojOk'
Write-Host "Q-011 newproj $npHead $npEmpty $npRemembered"
# QUEUE Q-028: Browse... > Choose Folder picked sample_newbrowse; Create wrote sample_newbrowse\Beta\Beta.PrjPcb
$unb = Read-Json (Join-Path $Out "ui_script_newbrowse.json")
$nbFile = Join-Path (Join-Path (Join-Path $Out "sample_newbrowse") "Beta") "Beta.PrjPcb"
$nbHead = (Test-Path $nbFile) -and ([System.IO.File]::ReadAllText($nbFile).StartsWith("[Design]`r`n"))
$newbrowseOk = $nbHead -and ($unb.ok -eq $true) -and ($unb.steps_done -eq $unb.steps_total)
$sheetsOk = $sheetsOk -and $newbrowseOk; Note-Sheets 'install_test.ps1 Q-028 newbrowseOk'
Write-Host "Q-028 newbrowse $nbHead"
# QUEUE Q-100: the placed No ERC marker edited in Properties - sample_noercprops\Child.SchDoc holds two records 22, one with
# Symbol=Small Cross and without SuppressAll
$unq = Read-Json (Join-Path $Out "ui_script_noercprops.json")
$nqText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_noercprops") "Child.SchDoc")))
$nqRecs = @([regex]::Matches($nqText, "\|RECORD=22\|[^\x00]*") | ForEach-Object { $_.Value })
$nqSmall = @($nqRecs | Where-Object { $_.Contains("|Symbol=Small Cross") })
$noercpropsOk = ($nqRecs.Count -eq 2) -and ($nqSmall.Count -eq 1) -and (-not $nqSmall[0].Contains("SuppressAll")) -and ($unq.ok -eq $true) -and ($unq.steps_done -eq $unq.steps_total)
$sheetsOk = $sheetsOk -and $noercpropsOk; Note-Sheets 'install_test.ps1 Q-100 noercpropsOk'
Write-Host "Q-100 noercprops $($nqRecs.Count)"
# QUEUE Q-402 step 2: noercval - both pins of R1 patched to Input pins (each patch hit once); a Generic No ERC marker on
# the SIG wire and one on the connection point of pin 1 silence the pin checks of Project > Validate (5 -> 2 -> 0
# violations in the script's steps); the saved Child.SchDoc holds three records 22 (two new, SuppressAll=T) and the
# Messages of the last Validate (project read back from disk) hold the header alone, none of the three pin-check kinds
$unv = Read-Json (Join-Path $Out "ui_script_noercval.json")
$nvText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_noercval") "Child.SchDoc")))
$nvRecs = @([regex]::Matches($nvText, "\|RECORD=22\|[^\x00]*") | ForEach-Object { $_.Value })
$nvSuppress = @($nvRecs | Where-Object { $_.Contains("|SuppressAll=T") }).Count
$nvHitsF = Join-Path $Out "patch_noercval.txt"
$nvHits = ""
if (Test-Path $nvHitsF) { $nvHits = (Get-Content $nvHitsF -Raw).Trim() }
$nvKinds = @()
if ($unv.extra -and $unv.extra.message_kinds) { $nvKinds = @($unv.extra.message_kinds.PSObject.Properties | ForEach-Object { [string]$_.Name }) }
$nvPin = @($nvKinds | Where-Object { $_ } | Where-Object { $_.Contains("floating input pins") -or $_.Contains("no driving source") -or $_.Contains("Unconnected objects in net") }).Count
$noercvalOk = ($nvHits -eq "1 1") -and ($nvRecs.Count -eq 3) -and ($nvSuppress -eq 2) -and ($unv.extra.messages -eq 1) -and ($nvPin -eq 0) -and ($unv.ok -eq $true) -and ($unv.steps_done -eq $unv.steps_total)
$sheetsOk = $sheetsOk -and $noercvalOk; Note-Sheets 'install_test.ps1 Q-402 noercvalOk'
Write-Host "Q-402 noercval patch=$nvHits recs=$($nvRecs.Count) suppress=$nvSuppress messages=$($unv.extra.messages) pin=$nvPin $($unv.steps_done)/$($unv.steps_total)"
# QUEUE Q-400 step 1: offsheet - an Off Sheet Connector and a net label of one name stay two nets (both patches of
# Child.SchDoc hit once; the findings are steps of the script); the saved connector is renamed and still a connector;
# step 2: picked on its own symbol, Style changed from Right to Left (stored without the key)
$uos = Read-Json (Join-Path $Out "ui_script_offsheet.json")
$osText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_offsheet") "Child.SchDoc")))
$osRecs = @([regex]::Matches($osText, "\|RECORD=17\|[^\x00]*") | ForEach-Object { $_.Value })
$osGood = @($osRecs | Where-Object { $_.Contains("|Text=OS1") -and $_.Contains("|IsCrossSheetConnector=T") -and -not $_.Contains("|Style=") }).Count
$osHitsF = Join-Path $Out "patch_offsheet.txt"
$osHits = ""
if (Test-Path $osHitsF) { $osHits = (Get-Content $osHitsF -Raw).Trim() }
$offsheetOk = ($osHits -eq "1 1") -and ($osRecs.Count -eq 1) -and ($osGood -eq 1) -and ($uos.ok -eq $true) -and ($uos.steps_done -eq $uos.steps_total)
$sheetsOk = $sheetsOk -and $offsheetOk; Note-Sheets 'install_test.ps1 Q-400 offsheetOk'
Write-Host "Q-400 offsheet patch=$osHits recs=$($osRecs.Count) good=$osGood $($uos.steps_done)/$($uos.steps_total)"
# QUEUE Q-400 step 3: offplace - Place > Off Sheet Connector: the saved sheet has LINK7 and LINK8, both Right and turned up
$uop = Read-Json (Join-Path $Out "ui_script_offplace.json")
$opText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_offplace") "Child.SchDoc")))
$opRecs = @([regex]::Matches($opText, "\|RECORD=17\|[^\x00]*") | ForEach-Object { $_.Value } | Where-Object { $_.Contains("|Style=1|") -and $_.Contains("|Orientation=1|") -and $_.Contains("|IsCrossSheetConnector=T|") })
$op7 = @($opRecs | Where-Object { $_.Contains("|Text=LINK7|") }).Count
$op8 = @($opRecs | Where-Object { $_.Contains("|Text=LINK8|") }).Count
$offplaceOk = ($op7 -eq 1) -and ($op8 -eq 1) -and ($uop.ok -eq $true) -and ($uop.steps_done -eq $uop.steps_total)
$sheetsOk = $sheetsOk -and $offplaceOk; Note-Sheets 'install_test.ps1 Q-400 offplaceOk'
Write-Host "Q-400 offplace link7=$op7 link8=$op8 $($uop.steps_done)/$($uop.steps_total)"
# QUEUE Q-418: repeatsheet - a sheet symbol Repeat(CH,1,3) places its sheet three times (every check is a step of the
# script; nothing is saved)
$urs = Read-Json (Join-Path $Out "ui_script_repeatsheet.json")
$repeatsheetOk = ($urs.ok -eq $true) -and ($urs.steps_done -eq $urs.steps_total)
$sheetsOk = $sheetsOk -and $repeatsheetOk; Note-Sheets 'install_test.ps1 Q-418 repeatsheetOk'
Write-Host "Q-418 repeatsheet $($urs.steps_done)/$($urs.steps_total)"
# QUEUE Q-408: findtext - Edit > Find Text... (every check is a step of the script; nothing is saved)
$uft = Read-Json (Join-Path $Out "ui_script_findtext.json")
$findtextOk = ($uft.ok -eq $true) -and ($uft.steps_done -eq $uft.steps_total)
$sheetsOk = $sheetsOk -and $findtextOk; Note-Sheets 'install_test.ps1 Q-408 findtextOk'
Write-Host "Q-408 findtext $($uft.steps_done)/$($uft.steps_total)"
# QUEUE Q-383: systexts - special strings no file stores: found by their value, saved as typed
$ust383 = Read-Json (Join-Path $Out "ui_script_systexts.json")
$st383Sheet = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_systexts") "Top.SchDoc")))
$st383Saved = $st383Sheet.Contains("|Text==ProjectName+' '+VariantName+' '+CurrentDate|")
$systextsOk = $st383Saved -and ($ust383.ok -eq $true) -and ($ust383.steps_done -eq $ust383.steps_total)
$sheetsOk = $sheetsOk -and $systextsOk; Note-Sheets 'install_test.ps1 Q-383 systextsOk'
Write-Host "Q-383 systexts saved=$st383Saved $($ust383.steps_done)/$($ust383.steps_total)"
# QUEUE Q-409: replacetext - Edit > Replace Text...: the saved sheets have the port and the net label SYNC (was SIG) and the
# designator R7 (was R1)
$urt = Read-Json (Join-Path $Out "ui_script_replacetext.json")
$rtRecs = @{}
foreach ($rtDoc in "Child.SchDoc", "Top.SchDoc") {
    $rtText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_replacetext") $rtDoc)))
    $rtRecs[$rtDoc] = $rtText -split [regex]::Escape("|RECORD=")
}
$rtPort = @($rtRecs["Child.SchDoc"] | Where-Object { $_.StartsWith("18|") -and $_.Contains("|Name=SYNC|") }).Count
$rtLabel = @($rtRecs["Top.SchDoc"] | Where-Object { $_.StartsWith("25|") -and $_.Contains("|Text=SYNC|") }).Count
$rtPart = @($rtRecs["Child.SchDoc"] | Where-Object { $_.StartsWith("34|") -and $_.Contains("|Text=R7|") }).Count
$replacetextOk = ($rtPort -eq 1) -and ($rtLabel -eq 1) -and ($rtPart -eq 1) -and ($urt.ok -eq $true) -and ($urt.steps_done -eq $urt.steps_total)
$sheetsOk = $sheetsOk -and $replacetextOk; Note-Sheets 'install_test.ps1 Q-409 replacetextOk'
Write-Host "Q-409 replacetext port=$rtPort label=$rtLabel part=$rtPart $($urt.steps_done)/$($urt.steps_total)"
# QUEUE Q-406 / Q-407: alignsheet - Edit > Align and Move Selection by X, Y...: the saved Child.SchDoc has R1 at 3300, 2900
# mil and the note at 6300, 2900 mil (file units of 10 mil)
$ual = Read-Json (Join-Path $Out "ui_script_alignsheet.json")
$alText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_alignsheet") "Child.SchDoc")))
$alRecs = $alText -split [regex]::Escape("|RECORD=")
$alSaved = @($alRecs | Where-Object { ($_.StartsWith("1|") -and $_.Contains("|Location.X=330|Location.Y=290|")) -or ($_.StartsWith("28|") -and $_.Contains("|Location.X=630|Location.Y=290|")) }).Count
$alignsheetOk = ($alSaved -eq 2) -and ($ual.ok -eq $true) -and ($ual.steps_done -eq $ual.steps_total)
$sheetsOk = $sheetsOk -and $alignsheetOk; Note-Sheets 'install_test.ps1 Q-406 alignsheetOk'
Write-Host "Q-406 alignsheet saved=$alSaved $($ual.steps_done)/$($ual.steps_total)"
# QUEUE Q-012: Add New to Project wrote sample_adddoc\Sheet1.SchDoc (with the placed wire) and PCB1.PcbDoc, both listed in
# Demo.PrjPcb; Sheet2.SchDoc (Don't Save) is neither on disk nor in the project; Add Existing put
# ..\sample_adddoc_ext\Top.SchDoc into the project exactly once
$uadF = Join-Path $Out "ui_script_adddoc.json"
$uad = Read-Json $uadF
$adDir = Join-Path $Out "sample_adddoc"
$adPrj = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $adDir "Demo.PrjPcb")))
$adSheet = Join-Path $adDir "Sheet1.SchDoc"
$adWire = (Test-Path $adSheet) -and ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($adSheet)).Contains("|RECORD=27|"))
$adBoard = Test-Path (Join-Path $adDir "PCB1.PcbDoc")
$adListed = $adPrj.Contains("DocumentPath=Sheet1.SchDoc`r`n") -and $adPrj.Contains("DocumentPath=PCB1.PcbDoc`r`n")
$adDropped = (-not (Test-Path (Join-Path $adDir "Sheet2.SchDoc"))) -and (-not $adPrj.Contains("Sheet2"))
$adExisting = ([regex]::Matches($adPrj, [regex]::Escape("DocumentPath=..\sample_adddoc_ext\Top.SchDoc`r`n"))).Count -eq 1
$adddocOk = $adWire -and $adBoard -and $adListed -and $adDropped -and $adExisting -and ($uad.ok -eq $true) -and ($uad.steps_done -eq $uad.steps_total)
$sheetsOk = $sheetsOk -and $adddocOk; Note-Sheets 'install_test.ps1:868 $sheetsOk = $sheetsOk -and $adddocOk'
Write-Host "Q-012 adddoc $adWire $adBoard $adListed $adDropped $adExisting"
# QUEUE Q-029: the board from Add New (no via / text record to copy) saved with a via and a string - Vias6 holds one
# 321-byte multi-layer via record (kind 3, layer 74), Texts6 one 252-byte record with the string "String"
$ubv = Read-Json (Join-Path $Out "ui_script_blankvia.json")
$bvFile = Join-Path (Join-Path $Out "sample_blankvia") "PCB1.PcbDoc"
$bvText = ""
if (Test-Path $bvFile) { $bvText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($bvFile)) }
$bvVia = $bvText.Contains([string]([char]3) + [char]0x41 + [char]1 + [char]0 + [char]0 + [char]0x4a)
$bvTxt = $bvText.Contains([string]([char]5) + [char]0xfc + [char]0 + [char]0 + [char]0)
$bvStr = $bvText.Contains([string]([char]6) + "String")
$blankviaOk = $bvVia -and $bvTxt -and $bvStr -and ($ubv.ok -eq $true) -and ($ubv.steps_done -eq $ubv.steps_total)
$sheetsOk = $sheetsOk -and $blankviaOk; Note-Sheets 'install_test.ps1 Q-029 blankviaOk'
Write-Host "Q-029 blankvia $bvVia $bvTxt $bvStr"
# QUEUE Q-031: Save Copy As > Browse... > Choose Folder (Up from the project folder) wrote BrowseCopy.SchDoc into the
# output folder (next to sample_saveasbrowse), a schematic file; the project folder has no copy
$usb = Read-Json (Join-Path $Out "ui_script_saveasbrowse.json")
$sbFile = Join-Path $Out "BrowseCopy.SchDoc"
$sbSch = (Test-Path $sbFile) -and ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($sbFile)).Contains("Schematic Capture Binary File"))
$sbNoCopy = -not (Test-Path (Join-Path (Join-Path $Out "sample_saveasbrowse") "BrowseCopy.SchDoc"))
$saveasbrowseOk = $sbSch -and $sbNoCopy -and ($usb.ok -eq $true) -and ($usb.steps_done -eq $usb.steps_total)
$sheetsOk = $sheetsOk -and $saveasbrowseOk; Note-Sheets 'install_test.ps1 Q-031 saveasbrowseOk'
Write-Host "Q-031 saveasbrowse $sbSch $sbNoCopy"
# QUEUE Q-013: Save Copy As wrote sample_saveas\Backup.SchDoc and Save As Child2.SchDoc (both with the dragged note, so
# unlike the fresh Child.SchDoc); Child.SchDoc itself is unchanged; Demo.PrjPcb lists Child2.SchDoc instead of
# Child.SchDoc and not the backup
$usaF = Join-Path $Out "ui_script_saveas.json"
$usa = Read-Json $usaF
$saDir = Join-Path $Out "sample_saveas"
$saFresh = (Get-FileHash (Join-Path (Join-Path $Out "sample_fresh") "Child.SchDoc")).Hash
$saHash = { param($f) $p = Join-Path $saDir $f; if (Test-Path $p) { (Get-FileHash $p).Hash } else { "" } }
$saPrj = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $saDir "Demo.PrjPcb")))
$saBackup = ((& $saHash "Backup.SchDoc") -ne "") -and ((& $saHash "Backup.SchDoc") -ne $saFresh)
$saNew = ((& $saHash "Child2.SchDoc") -ne "") -and ((& $saHash "Child2.SchDoc") -ne $saFresh)
$saOld = (& $saHash "Child.SchDoc") -eq $saFresh
$saListed = $saPrj.Contains("DocumentPath=Child2.SchDoc`r`n") -and (-not $saPrj.Contains("DocumentPath=Child.SchDoc")) -and (-not $saPrj.Contains("Backup"))
$saveasOk = $saBackup -and $saNew -and $saOld -and $saListed -and ($usa.ok -eq $true) -and ($usa.steps_done -eq $usa.steps_total)
$sheetsOk = $sheetsOk -and $saveasOk; Note-Sheets 'install_test.ps1:905 $sheetsOk = $sheetsOk -and $saveasOk'
Write-Host "Q-013 saveas $saBackup $saNew $saOld $saListed"
# QUEUE Q-014: the first drag of Child.SchDoc was closed with Don't Save (dropped), the second saved by Close Project's
# question - the note moved 500 mil exactly ONCE (Location.X 150 -> 650, Corner.X 350 -> 850)
$ucc14F = Join-Path $Out "ui_script_closecmd.json"
$ucc14 = Read-Json $ucc14F
$cc14Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_closecmd") "Child.SchDoc")))
$cc14Rec = ($cc14Text -split "\|RECORD=28\|")[1]
if ($cc14Rec) { $cc14Rec = ($cc14Rec -split [char]0)[0] }
$cc14Loc = [bool]($cc14Rec -match "Location\.X=650\|")
$cc14Corner = [bool]($cc14Rec -match "Corner\.X=850\|")
$closecmdOk = $cc14Loc -and $cc14Corner -and ($ucc14.ok -eq $true) -and ($ucc14.steps_done -eq $ucc14.steps_total)
$sheetsOk = $sheetsOk -and $closecmdOk; Note-Sheets 'install_test.ps1:917 $sheetsOk = $sheetsOk -and $closecmdOk'
Write-Host "Q-014 closecmd $cc14Loc $cc14Corner"
# QUEUE Q-015: Place › Part with the two-part DUAL (Dual.SchLib) - U1 part 1 at 150, U1 part 2 at 250, U2 at 350 turned
# into part 2 by Properties › Part (file units of 10 mil); the designators are stored without the part letter
$upm15F = Join-Path $Out "ui_script_partmulti.json"
$upm15 = Read-Json $upm15F
$pm15Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_partmulti") "Child.SchDoc")))
$pm15Comp = @()
$pm15Des = @()
$pm15Cmt = @()
foreach ($pm15R in ($pm15Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $pm15Rec = (($pm15R -split [char]0)[0]) + "|"
    if ($pm15Rec.StartsWith("1|") -and ($pm15Rec -match "(?i)\|LibReference=DUAL\|")) {
        $pm15X = if ($pm15Rec -match "(?i)\|Location\.X=([^|]*)\|") { [int]$Matches[1] } else { 0 }
        $pm15P = if ($pm15Rec -match "(?i)\|CurrentPartId=([^|]*)\|") { [int]$Matches[1] } else { 1 }
        $pm15Comp += "$pm15X/$pm15P"
    }
    if ($pm15Rec.StartsWith("34|") -and ($pm15Rec -match "(?i)\|Text=(U[^|]*)\|")) { $pm15Des += $Matches[1] }
    # Q-329: DUAL has no comment in the library ("*") - each placed part shows its name, 10 (100 mil) under its body
    if ($pm15Rec.StartsWith("41|") -and ($pm15Rec -match "(?i)\|Name=Comment\|") -and ($pm15Rec -notmatch "(?i)\|IsHidden=") -and ($pm15Rec -match "(?i)\|Text=(DUAL|\*)\|")) {
        $pm15T = $Matches[1]
        $pm15CX = if ($pm15Rec -match "(?i)\|Location\.X=([^|]*)\|") { $Matches[1] } else { "0" }
        $pm15CY = if ($pm15Rec -match "(?i)\|Location\.Y=([^|]*)\|") { $Matches[1] } else { "0" }
        $pm15Cmt += "$pm15CX/$pm15CY/$pm15T"
    }
}
$pm15CmtOk = (($pm15Cmt | Sort-Object) -join ",") -eq "140/134/DUAL,240/134/DUAL,340/134/DUAL"
$pm15CompOk = (($pm15Comp | Sort-Object) -join ",") -eq "150/1,250/2,350/2"
$pm15DesOk = (($pm15Des | Sort-Object) -join ",") -eq "U1,U1,U2"
$partmultiOk = $pm15CompOk -and $pm15DesOk -and $pm15CmtOk -and ($upm15.ok -eq $true) -and ($upm15.steps_done -eq $upm15.steps_total)
$sheetsOk = $sheetsOk -and $partmultiOk; Note-Sheets 'install_test.ps1:938 $sheetsOk = $sheetsOk -and $partmultiOk'
Write-Host "Q-015 partmulti $pm15CompOk $pm15DesOk $pm15CmtOk"
# QUEUE Q-032: Alpha Numeric Suffix is a user preference - preferences.json of the step's config folder holds Colon, the
# saved sheet keeps the two DUAL parts as CurrentPartId 1 / 2 and designators without any suffix; both runs drew the form
$ps32U1 = Read-Json (Join-Path $Out "ui_script_partsuffix.json")
$ps32U2 = Read-Json (Join-Path $Out "ui_script_partsuffix2.json")
$ps32Pref = $null
try { $ps32Pref = (Get-Content -Raw -Encoding UTF8 (Join-Path (Join-Path $Out "partsuffix_cfg") "preferences.json") | ConvertFrom-Json).part_suffix } catch { $ps32Pref = $null }
$ps32Text = ""
try { $ps32Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_partsuffix") "Child.SchDoc"))) } catch { $ps32Text = "" }
$ps32Comp = @()
$ps32Des = @()
foreach ($ps32R in ($ps32Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $ps32Rec = (($ps32R -split [char]0)[0]) + "|"
    if ($ps32Rec.StartsWith("1|") -and ($ps32Rec -match "(?i)\|LibReference=DUAL\|")) {
        $ps32X = if ($ps32Rec -match "(?i)\|Location\.X=([^|]*)\|") { [int]$Matches[1] } else { 0 }
        $ps32P = if ($ps32Rec -match "(?i)\|CurrentPartId=([^|]*)\|") { [int]$Matches[1] } else { 1 }
        $ps32Comp += "$ps32X/$ps32P"
    }
    if ($ps32Rec.StartsWith("34|") -and ($ps32Rec -match "(?i)\|Text=(U[^|]*)\|")) { $ps32Des += $Matches[1] }
}
$ps32PrefOk = $ps32Pref -eq "Colon"
$ps32CompOk = (($ps32Comp | Sort-Object) -join ",") -eq "150/1,250/2"
$ps32DesOk = ($ps32Des -join ",") -eq "U1,U1"
$partsuffixOk = $ps32PrefOk -and $ps32CompOk -and $ps32DesOk -and ($ps32U1.ok -eq $true) -and ($ps32U1.steps_done -eq $ps32U1.steps_total) -and ($ps32U2.ok -eq $true) -and ($ps32U2.steps_done -eq $ps32U2.steps_total)
$sheetsOk = $sheetsOk -and $partsuffixOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $partsuffixOk'
Write-Host "Q-032 partsuffix $ps32PrefOk $ps32CompOk $ps32DesOk"
# QUEUE Q-016: Document Options › electrical grid on with Snap Distance 50 mil, Snap Grid 10 mil (sheet record, file units
# of 10 mil); the wire started 30 mil off the SIG port snapped onto it (5000,2000 mil) - the snap grid alone gives 503,203
$ueg16F = Join-Path $Out "ui_script_elecgrid.json"
$ueg16 = Read-Json $ueg16F
$eg16Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_elecgrid") "Child.SchDoc")))
$eg16Sheet = $false
$eg16Wire = $false
foreach ($eg16R in ($eg16Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $eg16Rec = (($eg16R -split [char]0)[0]) + "|"
    if ($eg16Rec.StartsWith("31|")) {
        $eg16Sheet = ($eg16Rec -match "(?i)\|HotSpotGridOn=T\|") -and ($eg16Rec -match "(?i)\|HotSpotGridSize=5\|") -and ($eg16Rec -match "(?i)\|SnapGridSize=1\|")
    }
    if ($eg16Rec.StartsWith("27|") -and ($eg16Rec -match "(?i)\|LocationCount=2\|") -and ($eg16Rec -match "(?i)\|X1=500\|") -and ($eg16Rec -match "(?i)\|Y1=200\|") -and ($eg16Rec -match "(?i)\|X2=560\|") -and ($eg16Rec -match "(?i)\|Y2=200\|")) { $eg16Wire = $true }
}
$elecgridOk = $eg16Sheet -and $eg16Wire -and ($ueg16.ok -eq $true) -and ($ueg16.steps_done -eq $ueg16.steps_total)
$sheetsOk = $sheetsOk -and $elecgridOk; Note-Sheets 'install_test.ps1:955 $sheetsOk = $sheetsOk -and $elecgridOk'
Write-Host "Q-016 elecgrid $eg16Sheet $eg16Wire"
# QUEUE Q-338: netnegate / netnegate2 - the placed and the edited net name keep their backslashes in the saved sheet, the
# reopened sheet shows both bars
$nn338 = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_netnegate") "Child.SchDoc")))
$nn338Saved = @('N\R\S\T\', 'D\9', 'D\8') | ForEach-Object { [regex]::Matches($nn338, [regex]::Escape("|Text=" + $_) + '[|\x00]').Count }
$netnegateOk = ($nn338Saved -join ',') -eq '1,1,0'
foreach ($nn338F in @("ui_script_netnegate.json", "ui_script_netnegate2.json")) {
    $nn338U = Read-Json (Join-Path $Out $nn338F)
    $netnegateOk = $netnegateOk -and ($nn338U.ok -eq $true) -and ($nn338U.steps_done -eq $nn338U.steps_total)
}
$sheetsOk = $sheetsOk -and $netnegateOk; Note-Sheets 'install_test.ps1 Q-338 netnegateOk'
Write-Host "Q-338 netnegate $($nn338Saved -join ',')"
# QUEUE Q-348: G / Shift+G / Snap On-Off / View > Grids > Toggle Snap Grid on Child.SchDoc, saved snap grid 10 mil (file
# units of 10 mil) with snap on
$usn348 = Read-Json (Join-Path $Out "ui_script_sheetsnap.json")
$sn348Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_sheetsnap") "Child.SchDoc")))
$sn348Sheet = $false
foreach ($sn348R in ($sn348Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $sn348Rec = (($sn348R -split [char]0)[0]) + "|"
    if ($sn348Rec.StartsWith("31|")) {
        $sn348Sheet = ($sn348Rec -match "(?i)\|SnapGridSize=2\|") -and ($sn348Rec -match "(?i)\|SnapGridSize_Frac=50000\|") -and ($sn348Rec -match "(?i)\|SnapGridOn=T\|")
    }
}
$sheetsnapOk = $sn348Sheet -and ($usn348.ok -eq $true) -and ($usn348.steps_done -eq $usn348.steps_total)
$sheetsOk = $sheetsOk -and $sheetsnapOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $sheetsnapOk'
Write-Host "Q-348 sheetsnap $sn348Sheet"
# QUEUE Q-347 / Q-306: docoptions - Properties > Page Options of Child.SchDoc, saved: a custom page with a title block
$udo347 = Read-Json (Join-Path $Out "ui_script_docoptions.json")
$do347Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_docoptions") "Child.SchDoc")))
$do347Saved = $false
foreach ($do347R in ($do347Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $do347Rec = (($do347R -split [char]0)[0]) + "|"
    if ($do347Rec.StartsWith("31|")) {
        $do347Saved = ($do347Rec -notmatch "\|(SheetStyle|ReferenceZonesOn)=")
        foreach ($do347Key in @("UseCustomSheet=T", "CustomX=1300", "CustomY=1570", "CustomXZones=5", "CustomYZones=4", "CustomMarginWidth=30", "TitleBlockOn=T", "BorderOn=T")) {
            $do347Saved = $do347Saved -and $do347Rec.Contains("|$do347Key|")
        }
    }
}
$docoptionsOk = $do347Saved -and ($udo347.ok -eq $true) -and ($udo347.steps_done -eq $udo347.steps_total)
$sheetsOk = $sheetsOk -and $docoptionsOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $docoptionsOk'
Write-Host "Q-347 docoptions $do347Saved"
# QUEUE Q-371: selcopper - Edit > Select > Connected Copper / Ctrl+H on Demo.PcbDoc: the copper piece under each click is
# the selection, Esc ends the command (every check is a step of the script)
$usc371 = Read-Json (Join-Path $Out "ui_script_selcopper.json")
$selcopperOk = ($usc371.ok -eq $true) -and ($usc371.steps_done -eq $usc371.steps_total)
$sheetsOk = $sheetsOk -and $selcopperOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $selcopperOk'
Write-Host "Q-371 selcopper $selcopperOk $($usc371.steps_done) / $($usc371.steps_total)"
# QUEUE Q-372: selphys - Edit > Select > Physical Connection (+ Single Layer) on Demo.PcbDoc: track + via between the
# pads, the track alone on its layer, right-click entry (every check is a step of the script)
$usc372 = Read-Json (Join-Path $Out "ui_script_selphys.json")
$selphysOk = ($usc372.ok -eq $true) -and ($usc372.steps_done -eq $usc372.steps_total)
$sheetsOk = $sheetsOk -and $selphysOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $selphysOk'
Write-Host "Q-372 selphys $selphysOk $($usc372.steps_done) / $($usc372.steps_total)"
# QUEUE Q-373, Q-385: boardselect - Edit > Select and Edit > Deselect on Demo.PcbDoc, the script waits for the number
# of selected objects after every command
$ubs373 = Read-Json (Join-Path $Out "ui_script_boardselect.json")
$boardselectOk = ($ubs373.ok -eq $true) -and ($ubs373.steps_done -eq $ubs373.steps_total)
$sheetsOk = $sheetsOk -and $boardselectOk; Note-Sheets 'install_test.ps1 Q-373 boardselectOk'
Write-Host "Q-373 boardselect $boardselectOk $($ubs373.steps_done) / $($ubs373.steps_total)"
# QUEUE Q-397: picklist - a click on two board objects on top of each other opens the pick list; Esc, a chosen row, one
# object without a list, the preference off (every check is a step of the script)
$upl397 = Read-Json (Join-Path $Out "ui_script_picklist.json")
$picklistOk = ($upl397.ok -eq $true) -and ($upl397.steps_done -eq $upl397.steps_total)
$sheetsOk = $sheetsOk -and $picklistOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $picklistOk'
Write-Host "Q-397 picklist $picklistOk $($upl397.steps_done) / $($upl397.steps_total)"
# QUEUE Q-495: cursorinfo - Shift+H and the net under the pointer on Demo.PcbDoc (every check is a step of the script)
$uci495 = Read-Json (Join-Path $Out "ui_script_cursorinfo.json")
$cursorinfoOk = ($uci495.ok -eq $true) -and ($uci495.steps_done -eq $uci495.steps_total)
$sheetsOk = $sheetsOk -and $cursorinfoOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $cursorinfoOk'
Write-Host "Q-495 cursorinfo $cursorinfoOk $($uci495.steps_done) / $($uci495.steps_total)"
# QUEUE Q-398: arrangerect - Tools > Component Placement > Arrange Within Rectangle: the saved Demo.PcbDoc has R1 and MH1
# at their places in the clicked rectangle (800 ... 1300 x 700 ... 1000 mil), side by side on the 0.1 mm snap grid
$uar398 = Read-Json (Join-Path $Out "ui_script_arrangerect.json")
$ar398Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_arrangerect") "Demo.PcbDoc")))
$ar398Saved = $ar398Text.Contains("|X=850.3937mil|Y=980.315mil|PATTERN=R0603|") -and $ar398Text.Contains("|X=921.2598mil|Y=988.189mil|PATTERN=MH|")
$arrangerectOk = $ar398Saved -and ($uar398.ok -eq $true) -and ($uar398.steps_done -eq $uar398.steps_total)
$sheetsOk = $sheetsOk -and $arrangerectOk; Note-Sheets 'install_test.ps1 Q-398 arrangerectOk'
Write-Host "Q-398 arrangerect saved=$ar398Saved $($uar398.steps_done) / $($uar398.steps_total)"
# QUEUE Q-482: reposition - the saved Demo.PcbDoc has R1, turned by 90 degrees, and MH1 at the clicked places (900, 700)
# and (1200, 700) mil on the 0.1 mm snap grid
$urp482 = Read-Json (Join-Path $Out "ui_script_reposition.json")
$rp482Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_reposition") "Demo.PcbDoc")))
$rp482Saved = $rp482Text.Contains("|X=901.5748mil|Y=700.7874mil|PATTERN=R0603|ROTATION= 9.00000000000000E+0001|") -and $rp482Text.Contains("|X=1200.7874mil|Y=700.7874mil|PATTERN=MH|ROTATION= 0.0|")
$repositionOk = $rp482Saved -and ($urp482.ok -eq $true) -and ($urp482.steps_done -eq $urp482.steps_total)
$sheetsOk = $sheetsOk -and $repositionOk; Note-Sheets 'install_test.ps1 Q-482 repositionOk'
Write-Host "Q-482 reposition saved=$rp482Saved $($urp482.steps_done) / $($urp482.steps_total)"
# QUEUE Q-504: placeimage - Place > Image...: the saved Demo.PcbDoc has two regions on Bottom Overlay, in both region streams,
# one of them with one hole (the u16 eight bytes before the text of the record)
$upi504 = Read-Json (Join-Path $Out "ui_script_placeimage.json")
$pi504Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_placeimage") "Demo.PcbDoc")))
$pi504Holes = @([regex]::Matches($pi504Text, 'V7_LAYER=BOTTOMOVERLAY\|') | ForEach-Object { [int]$pi504Text[$_.Index - 8] } | Sort-Object) -join ','
$placeimageOk = ($pi504Holes -eq '0,0,1,1') -and ($upi504.ok -eq $true) -and ($upi504.steps_done -eq $upi504.steps_total)
$sheetsOk = $sheetsOk -and $placeimageOk; Note-Sheets 'install_test.ps1 Q-504 placeimageOk'
Write-Host "Q-504 placeimage holes=$pi504Holes $($upi504.steps_done) / $($upi504.steps_total)"
# fpmodel - PCB Library > 3D Model...: the body record of R0603 in the saved Sample.PcbLib names the embedded model, turned by
# 90 degrees about Z and 0.1 mm above the board
$ufpm = Read-Json (Join-Path $Out "ui_script_fpmodel.json")
$fpmText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fpmodel") "Sample.PcbLib")))
$fpmSaved = $fpmText.Contains('|MODEL.EMBED=TRUE|MODEL.NAME=box.step|') -and $fpmText.Contains('|MODEL.3D.ROTZ=90.000|MODEL.3D.DZ=3.937mil|')
$fpmodelOk = $fpmSaved -and ($ufpm.ok -eq $true) -and ($ufpm.steps_done -eq $ufpm.steps_total)
$sheetsOk = $sheetsOk -and $fpmodelOk; Note-Sheets 'install_test.ps1 fpmodelOk'
Write-Host "fpmodel saved=$fpmSaved $($ufpm.steps_done) / $($ufpm.steps_total)"
# fpupdate - Tools > Update Footprints From Libraries...: the saved Demo.PcbDoc has the 3D model of R1 from Sample.PcbLib
$ufpu = Read-Json (Join-Path $Out "ui_script_fpupdate.json")
$fpuText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fpupdate") "Demo.PcbDoc")))
$fpuSaved = $fpuText.Contains('|MODEL.NAME=box.step|')
$fpupdateOk = $fpuSaved -and ($ufpu.ok -eq $true) -and ($ufpu.steps_done -eq $ufpu.steps_total)
$sheetsOk = $sheetsOk -and $fpupdateOk; Note-Sheets 'install_test.ps1 fpupdateOk'
Write-Host "fpupdate saved=$fpuSaved $($ufpu.steps_done) / $($ufpu.steps_total)"
# padprops - Properties of a pad: the saved Sample.PcbLib has the rectangular surface pad 0.6 x 1.2 mm without a hole and
# the through-hole pad 1.6 x 1.2 mm with a slot of 0.7 x 1.1 mm at 90 degrees (sizes of the three layers, hole, shapes in the pad
# record; kind, length and angle of the slot)
$upad = Read-Json (Join-Path $Out "ui_script_padprops.json")
$padLatin = [System.Text.Encoding]::GetEncoding(28591)
$padLib = $padLatin.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_padprops") "Sample.PcbLib")))
function Get-PadText([int]$X, [int]$Y, [int]$Hole, [int]$Shape) {
    $b = New-Object System.Collections.Generic.List[byte]
    foreach ($v in @($X, $Y, $X, $Y, $X, $Y, $Hole)) { $b.AddRange([System.BitConverter]::GetBytes($v)) }
    foreach ($i in 1..3) { $b.Add([byte]$Shape) }
    $padLatin.GetString($b.ToArray())
}
$padSmd = $padLib.IndexOf((Get-PadText 236220 472441 0 2), [System.StringComparison]::Ordinal) -ge 0
$padHole = $padLib.IndexOf((Get-PadText 629921 472441 275591 1), [System.StringComparison]::Ordinal) -ge 0
$slotText = $padLatin.GetString([byte[]](@(2) + [System.BitConverter]::GetBytes([int]433071) + [System.BitConverter]::GetBytes([double]90)))
$padSlot = $padLib.IndexOf($slotText, [System.StringComparison]::Ordinal) -ge 0
$padpropsOk = $padSmd -and $padHole -and $padSlot -and ($upad.ok -eq $true) -and ($upad.steps_done -eq $upad.steps_total)
$sheetsOk = $sheetsOk -and $padpropsOk; Note-Sheets 'install_test.ps1 padpropsOk'
Write-Host "padprops smd=$padSmd hole=$padHole slot=$padSlot $($upad.steps_done) / $($upad.steps_total)"
# QUEUE Q-456: pouredge - the GND pour dragged over the right board edge (40 mm): its copper beyond 40.5 mm is in the
# Gerber file of the bottom layer, and the script has seen the warning at the output and in Order PCB
$uo456 = Read-Json (Join-Path $Out "ui_script_pouredge.json")
$o456Text = [System.IO.File]::ReadAllText((Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_pouredge") "Project Outputs for Demo") "Gerber") "copper_l2.gbr"))
$o456Copper = @([regex]::Matches($o456Text, "(?m)^X(\d+)Y") | Where-Object { [long]$_.Groups[1].Value -gt 40500000 }).Count -gt 0
$pouredgeOk = $o456Copper -and ($uo456.ok -eq $true) -and ($uo456.steps_done -eq $uo456.steps_total)
$sheetsOk = $sheetsOk -and $pouredgeOk; Note-Sheets 'install_test.ps1 Q-456 pouredgeOk'
Write-Host "Q-456 pouredge copper=$o456Copper $($uo456.steps_done) / $($uo456.steps_total)"
# QUEUE Q-395: boardorigin - Edit > Origin > Set: the board record of the saved Demo.PcbDoc has the clicked origin
$uo395 = Read-Json (Join-Path $Out "ui_script_boardorigin.json")
$o395Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_boardorigin") "Demo.PcbDoc")))
$o395Saved = $o395Text.Contains("|ORIGINX=1000mil|ORIGINY=500mil|")
$boardoriginOk = $o395Saved -and ($uo395.ok -eq $true) -and ($uo395.steps_done -eq $uo395.steps_total)
$sheetsOk = $sheetsOk -and $boardoriginOk; Note-Sheets 'install_test.ps1 Q-395 boardoriginOk'
Write-Host "Q-395 boardorigin saved=$o395Saved $($uo395.steps_done) / $($uo395.steps_total)"
# QUEUE Q-440: pourshelve - the GND pour shelved and saved: its record keeps the layer and the name of its net
$uo440 = Read-Json (Join-Path $Out "ui_script_pourshelve.json")
$o440Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pourshelve") "Demo.PcbDoc")))
$o440Saved = [regex]::IsMatch($o440Text, "\|SHELVED=TRUE\|[^\x00]*RESTORELAYER=BOTTOM[^\x00]*\|RESTORENET=GND[|\x00]")
$pourshelveOk = $o440Saved -and ($uo440.ok -eq $true) -and ($uo440.steps_done -eq $uo440.steps_total)
$sheetsOk = $sheetsOk -and $pourshelveOk; Note-Sheets 'install_test.ps1 Q-440 pourshelveOk'
Write-Host "Q-440 pourshelve saved=$o440Saved $($uo440.steps_done) / $($uo440.steps_total)"
# QUEUE Q-344: altdrag - Alt held during a board drag keeps one axis: the saved Demo.PcbDoc has R1 still at Y 600 mil and
# the free pad 1 (70 mil) still at X 300 mil, both moved along the other axis on the 0.1 mm snap grid
$uad344 = Read-Json (Join-Path $Out "ui_script_altdrag.json")
$ad344Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_altdrag") "Demo.PcbDoc")))
$ad344Saved = $ad344Text.Contains("|X=450.3937mil|Y=600mil|PATTERN=R0603|") -and $ad344Text.Contains((Get-I32Pattern @(3000000, 9905512, 700000)))
$altdragOk = $ad344Saved -and ($uad344.ok -eq $true) -and ($uad344.steps_done -eq $uad344.steps_total)
$sheetsOk = $sheetsOk -and $altdragOk; Note-Sheets 'install_test.ps1 Q-344 altdragOk'
Write-Host "Q-344 altdrag saved=$ad344Saved $($uad344.steps_done) / $($uad344.steps_total)"
# QUEUE Q-293: ctrldrag - a part dragged with Ctrl held moves alone: the saved Child.SchDoc has R1 at its new place and
# both of its wires where they were
$ucd293 = Read-Json (Join-Path $Out "ui_script_ctrldrag.json")
$cd293Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_ctrldrag") "Child.SchDoc")))
$cd293Saved = $cd293Text.Contains("|RECORD=1|Location.X=350|Location.Y=320|") -and $cd293Text.Contains("|X1=300|Y1=340|X2=300|Y2=400|") -and $cd293Text.Contains("|X1=300|Y1=260|X2=300|Y2=200|X3=500|Y3=200|")
$ctrldragOk = $cd293Saved -and ($ucd293.ok -eq $true) -and ($ucd293.steps_done -eq $ucd293.steps_total)
$sheetsOk = $sheetsOk -and $ctrldragOk; Note-Sheets 'install_test.ps1 Q-293 ctrldragOk'
Write-Host "Q-293 ctrldrag saved=$cd293Saved $($ucd293.steps_done) / $($ucd293.steps_total)"
# QUEUE Q-233: xprobe - Tools > Cross Probe between the sheet and the board (edits nothing, so the report is the proof)
$uxp233 = Read-Json (Join-Path $Out "ui_script_xprobe.json")
$xprobeOk = ($uxp233.ok -eq $true) -and ($uxp233.steps_done -eq $uxp233.steps_total)
$sheetsOk = $sheetsOk -and $xprobeOk; Note-Sheets 'install_test.ps1 Q-233 xprobeOk'
Write-Host "Q-233 xprobe $xprobeOk $($uxp233.steps_done) / $($uxp233.steps_total)"
# QUEUE Q-483: netcolors - View > Set Net Colors on two sheets, F5 on the board, clearing; the sheets and the project
# file are the same bytes as those of the xprobe sample, which never had a net color
$unc483 = Read-Json (Join-Path $Out "ui_script_netcolors.json")
$nc483 = @(foreach ($n in 'Top.SchDoc', 'Child.SchDoc', 'Demo.PrjPcb') {
    $a483 = (Get-FileHash (Join-Path (Join-Path $Out 'sample_netcolors') $n) -Algorithm SHA256).Hash
    $b483 = (Get-FileHash (Join-Path (Join-Path $Out 'sample_xprobe') $n) -Algorithm SHA256).Hash
    [bool]$a483 -and ($a483 -eq $b483)
})
$netcolorsOk = ($nc483.Count -eq 3) -and ($nc483 -notcontains $false) -and ($unc483.ok -eq $true) -and ($unc483.steps_done -eq $unc483.steps_total)
$sheetsOk = $sheetsOk -and $netcolorsOk; Note-Sheets 'install_test.ps1 Q-483 netcolorsOk'
Write-Host "Q-483 netcolors $nc483 $($unc483.steps_done) / $($unc483.steps_total)"
# QUEUE Q-386: sheetnet - the net highlight on the sheets and Edit > Select > Connection (edits nothing, so the
# report is the proof)
$unh386 = Read-Json (Join-Path $Out "ui_script_sheetnet.json")
$sheetnetOk = ($unh386.ok -eq $true) -and ($unh386.steps_done -eq $unh386.steps_total)
$sheetsOk = $sheetsOk -and $sheetnetOk; Note-Sheets 'install_test.ps1 Q-386 sheetnetOk'
Write-Host "Q-386 sheetnet $sheetnetOk $($unh386.steps_done) / $($unh386.steps_total)"
# QUEUE Q-233: xselect - Tools > Cross Select Mode, sheet to board and back (edits nothing, so the report is the proof)
$uxs233 = Read-Json (Join-Path $Out "ui_script_xselect.json")
$xselectOk = ($uxs233.ok -eq $true) -and ($uxs233.steps_done -eq $uxs233.steps_total)
$sheetsOk = $sheetsOk -and $xselectOk; Note-Sheets 'install_test.ps1 Q-233 xselectOk'
Write-Host "Q-233 xselect $xselectOk $($uxs233.steps_done) / $($uxs233.steps_total)"
# QUEUE Q-233: xwindows - the sheet in a window of its own, the board in the main window (edits nothing)
$uxw233 = Read-Json (Join-Path $Out "ui_script_xwindows.json")
$xwindowsOk = ($uxw233.ok -eq $true) -and ($uxw233.steps_done -eq $uxw233.steps_total)
$sheetsOk = $sheetsOk -and $xwindowsOk; Note-Sheets 'install_test.ps1 Q-233 xwindowsOk'
Write-Host "Q-233 xwindows $xwindowsOk $($uxw233.steps_done) / $($uxw233.steps_total)"
# QUEUE Q-481: hierarchy - Tools > Up/Down Hierarchy and Ctrl + double-click between the sheets (the patch hit once)
$uhi481 = Read-Json (Join-Path $Out "ui_script_hierarchy.json")
$hi481F = Join-Path $Out "patch_hierarchy.txt"
$hi481Patch = (Test-Path $hi481F) -and ((Get-Content $hi481F -Raw).Trim() -eq "1")
$hierarchyOk = $hi481Patch -and ($uhi481.ok -eq $true) -and ($uhi481.steps_done -eq $uhi481.steps_total)
$sheetsOk = $sheetsOk -and $hierarchyOk; Note-Sheets 'install_test.ps1 Q-481 hierarchyOk'
Write-Host "Q-481 hierarchy $hierarchyOk $($uhi481.steps_done) / $($uhi481.steps_total)"
# QUEUE Q-285: pinshort - pads of R1 and R2 without a net dragged onto each other are a short; the report page (written
# by the last check, after Redo) names both pads
$uq285 = Read-Json (Join-Path $Out "ui_script_pinshort.json")
$q285Path = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_pinshort") "MoreViolations") "Project Outputs for MoreViolations") "Design Rule Check - MoreViolations.html"
$q285Text = if (Test-Path $q285Path) { [System.IO.File]::ReadAllText($q285Path) } else { "" }
$pinshortReport = $q285Text.Contains("Short-Circuit: Pad R1-2 touches Pad R2-1")
$pinshortOk = $pinshortReport -and ($uq285.ok -eq $true) -and ($uq285.steps_done -eq $uq285.steps_total)
$sheetsOk = $sheetsOk -and $pinshortOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $pinshortOk'
Write-Host "Q-285 pinshort $pinshortOk $($uq285.steps_done) / $($uq285.steps_total) report $pinshortReport"
# pdn / pdnerr - Power Analysis on Power/Power.PrjPcb: the report holds the drops worked out by hand (2 A: 5.957 mV in
# P3V3, 4.926 mV in GND), the setup lies beside the project; the sample writes the board before the project file, so a
# board file that is not newer than the project file was never written again
function Test-PdnStep($report, $sample, $name = "Power") {
    $r = Read-Json (Join-Path $Out $report)
    $d = Join-Path (Join-Path $Out $sample) $name
    $board = (Get-Item (Join-Path $d "$name.PcbDoc")).LastWriteTimeUtc
    ($r.ok -eq $true) -and ($r.steps_done -eq $r.steps_total) -and ($board -le (Get-Item (Join-Path $d "$name.PrjPcb")).LastWriteTimeUtc)
}
function Read-PdnPage($dir, $name) {
    $page = Join-Path (Join-Path $dir "Project Outputs for $name") "Power Analysis - $name.html"
    if (Test-Path $page) { [System.IO.File]::ReadAllText($page) } else { "" }
}
function Get-PdnDrops($text) {
    foreach ($net in @("P3V3", "GND")) {
        $m = [regex]::Match($text, "<td>$net</td>.*?>([0-9.]+) mV<")
        if ($m.Success) { [double]::Parse($m.Groups[1].Value, [cultureinfo]::InvariantCulture) } else { 0.0 }
    }
}
function Test-PdnDrops($drops) {
    ([math]::Abs($drops[0] - 5.957) -le 0.05957) -and ([math]::Abs($drops[1] - 4.926) -le 0.04926)
}
$pdnDir = Join-Path (Join-Path $Out "sample_pdn") "Power"
$pdnText = Read-PdnPage $pdnDir "Power"
$pdnDrops = @(Get-PdnDrops $pdnText)
$pdnOk = (Test-PdnStep "ui_script_pdn.json" "sample_pdn") -and (Test-PdnDrops $pdnDrops)
$pdnOk = $pdnOk -and $pdnText.Contains("not yet against a measured board")
$pdnFile = Join-Path $pdnDir "Power.TrPdn"
$pdnOk = $pdnOk -and (Test-Path $pdnFile) -and [System.IO.File]::ReadAllText($pdnFile).Contains('"current_ua": 2000000')
$pdnerrOk = (Test-PdnStep "ui_script_pdnerr.json" "sample_pdnerr") -and -not (Test-Path (Join-Path (Join-Path (Join-Path $Out "sample_pdnerr") "Power") "Power.TrPdn"))
# pdnsch - the same board with its schematic: the same drops
$pdnschText = Read-PdnPage (Join-Path (Join-Path $Out "sample_pdnsch") "PowerSheets") "PowerSheets"
$pdnschDrops = @(Get-PdnDrops $pdnschText)
$pdnschOk = (Test-PdnStep "ui_script_pdnsch.json" "sample_pdnsch" "PowerSheets") -and (Test-PdnDrops $pdnschDrops)
$pdnschOk = $pdnschOk -and -not $pdnschText.Contains("Schematic and board differ")
# pdnz - the impedance of a rail: the values the board does not give are saved with the setup, the load too
$pdnzFile = Join-Path (Join-Path (Join-Path $Out "sample_pdnz") "PowerPlanes") "PowerPlanes.TrPdn"
$pdnzOk = (Test-PdnStep "ui_script_pdnz.json" "sample_pdnz" "PowerPlanes") -and (Test-Path $pdnzFile)
if ($pdnzOk) {
    $pdnzSet = @((Read-Json $pdnzFile).impedance)
    $pdnzEsr = @($pdnzSet[0].capacitors | ForEach-Object { $_.esr_uohm }) -join ","
    $pdnzOk = ($pdnzSet.Count -eq 1) -and ($pdnzSet[0].load.designator -eq "U1") -and ($pdnzEsr -eq "5000,20000,20000,20000")
}
$pdnzPage = Join-Path (Join-Path (Join-Path $Out "sample_pdnz") "PowerPlanes") "Project Outputs for PowerPlanes"
$pdnzPage = Join-Path $pdnzPage "Impedance - PowerPlanes.html"
$pdnzText = if (Test-Path $pdnzPage) { [System.IO.File]::ReadAllText($pdnzPage) } else { "" }
$pdnzOk = $pdnzOk -and $pdnzText.Contains("Proposed capacitors (1)") -and $pdnzText.Contains("not yet against a measured board")
$sheetsOk = $sheetsOk -and $pdnOk -and $pdnerrOk -and $pdnschOk -and $pdnzOk
Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $pdnOk -and $pdnerrOk -and $pdnschOk -and $pdnzOk'
Write-Host "Power Analysis pdn $pdnOk drops in mV $($pdnDrops -join ', ') pdnerr $pdnerrOk pdnsch $pdnschOk $($pdnschDrops -join ', ') pdnz $pdnzOk"
# QUEUE Q-033: electrical grid while dragging / pasting (file units of 10 mil, Snap Grid 10 mil): the pasted copy of R1
# sits at 300,160 (its pin 1 end on the junction; the grid alone gives 299,162), the dragged R1 at 500,240 (pin 2 end on
# the SIG port; the grid alone gives 499,242)
$ued33F = Join-Path $Out "ui_script_elecdrag.json"
$ued33 = Read-Json $ued33F
$ed33Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_elecdrag") "Child.SchDoc")))
$ed33Res = @()
foreach ($ed33R in ($ed33Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $ed33Rec = (($ed33R -split [char]0)[0]) + "|"
    if ($ed33Rec.StartsWith("1|") -and ($ed33Rec -match "(?i)\|LibReference=RES\|") -and ($ed33Rec -match "(?i)\|Location\.X=(\d+)\|")) {
        $ed33X = $Matches[1]
        if ($ed33Rec -match "(?i)\|Location\.Y=(\d+)\|") { $ed33Res += "$ed33X,$($Matches[1])" }
    }
}
$ed33Saved = (($ed33Res | Sort-Object) -join ";") -eq "300,160;500,240"
$elecdragOk = $ed33Saved -and ($ued33.ok -eq $true) -and ($ued33.steps_done -eq $ued33.steps_total)
$sheetsOk = $sheetsOk -and $elecdragOk; Note-Sheets 'install_test.ps1:973 $sheetsOk = $sheetsOk -and $elecdragOk'
Write-Host "Q-033 elecdrag $ed33Saved $($ed33Res -join ';')"
# QUEUE Q-073: the Annotate settings stored in the project file when the window closed
$uao73F = Join-Path $Out "ui_script_annotateopts.json"
$uao73 = Read-Json $uao73F
$ao73Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_annotateopts") "Demo.PrjPcb")))
$ao73Ann = ""
$ao73Doc1 = ""
if ($ao73Text.Contains("[Annotate]")) { $ao73Ann = ($ao73Text -split "\[Annotate\]", 2)[1]; $ao73Ann = ($ao73Ann -split "\r\n\[", 2)[0] }
if ($ao73Text.Contains("[Document1]")) { $ao73Doc1 = ($ao73Text -split "\[Document1\]", 2)[1]; $ao73Doc1 = ($ao73Doc1 -split "\r\n\[", 2)[0] }
$ao73Saved = ("$ao73Ann`r`n").Contains("`r`nReplaceSubparts=1`r`n") -and ("$ao73Ann`r`n").Contains("`r`nMatchParameter1=Library Reference`r`n") -and (-not $ao73Ann.Contains("MatchParameter2=")) -and ("$ao73Doc1`r`n").Contains("`r`nAnnotationEnabled=1`r`n") -and $ao73Doc1.Contains("`r`nAnnotateOrder=0")
$annotateoptsOk = $ao73Saved -and ($uao73.ok -eq $true) -and ($uao73.steps_done -eq $uao73.steps_total)
$sheetsOk = $sheetsOk -and $annotateoptsOk; Note-Sheets 'install_test.ps1:985 $sheetsOk = $sheetsOk -and $annotateoptsOk'
Write-Host "Q-073 annotateopts $ao73Saved"
# QUEUE Q-106: Back Annotate Schematics from the WAS-IS file - R1 renamed R7 in Child.SchDoc, the WAS file only read
$uba106 = Read-Json (Join-Path $Out "ui_script_backannot.json")
$ba106Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_backannot") "Child.SchDoc")))
$ba106Was = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_backannot") "Demo 07.12.2026 02-30-00.WAS")))
$ba106Saved = $ba106Text.Contains("|Text=R7|Name=Designator|") -and (-not $ba106Text.Contains("|Text=R1|Name=Designator|")) -and (($ba106Was -replace "`r`n", "`n") -eq "r1 R7`nX9 X10`nR3`n")
$backannotOk = $ba106Saved -and ($uba106.ok -eq $true) -and ($uba106.steps_done -eq $uba106.steps_total)
$sheetsOk = $sheetsOk -and $backannotOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $backannotOk'
Write-Host "Q-106 backannot $ba106Saved"
# QUEUE Q-073: Number Schematic Sheets - the sheets' own parameters (records without an owner) and the project option
$usn73F = Join-Path $Out "ui_script_sheetnum.json"
$usn73 = Read-Json $usn73F
function Get-Sn73([string]$doc) {
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_sheetnum") $doc)))
    $m = @{}
    foreach ($r in ($t -split "\|RECORD=" | Select-Object -Skip 1)) {
        $rec = (($r -split [char]0)[0]) + "|"
        if ($rec.StartsWith("41|") -and -not ($rec -match "(?i)\|OwnerIndex=") -and ($rec -match "(?i)\|Name=([^|]*)\|")) {
            $n = $Matches[1]
            if ($rec -match "(?i)\|Text=([^|]*)\|") { $m[$n] = $Matches[1] }
        }
    }
    return $m
}
$sn73Top = Get-Sn73 "Top.SchDoc"
$sn73Child = Get-Sn73 "Child.SchDoc"
$sn73Prj = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_sheetnum") "Demo.PrjPcb")))
$sn73Saved = ($sn73Top["SheetNumber"] -eq "1") -and ($sn73Child["SheetNumber"] -eq "2") -and ($sn73Top["DocumentNumber"] -eq "1") -and ($sn73Child["DocumentNumber"] -eq "2") -and ($sn73Top["SheetTotal"] -eq "2") -and ($sn73Child["SheetTotal"] -eq "2") -and $sn73Prj.Contains("`r`nAutoSheetNumbering=1`r`n")
$sheetnumOk = $sn73Saved -and ($usn73.ok -eq $true) -and ($usn73.steps_done -eq $usn73.steps_total)
$sheetsOk = $sheetsOk -and $sheetnumOk; Note-Sheets 'install_test.ps1:1007 $sheetsOk = $sheetsOk -and $sheetnumOk'
Write-Host "Q-073 sheetnum $sn73Saved"
# QUEUE Q-460: winproject - a window with unapplied changes goes with its project, after a question (steps check all)
$uwp = Read-Json (Join-Path $Out "ui_script_winproject.json")
$winprojectOk = ($uwp.ok -eq $true) -and ($uwp.steps_done -eq $uwp.steps_total)
$sheetsOk = $sheetsOk -and $winprojectOk; Note-Sheets 'install_test.ps1 Q-460 winprojectOk'
Write-Host "Q-460 winproject $($uwp.steps_done)/$($uwp.steps_total)"
# QUEUE Q-399: entrysync - Synchronize Sheet Entries and Ports: the ports of the child sheet and the entry of the symbol
$ues399 = Read-Json (Join-Path $Out "ui_script_entrysync.json")
function Get-Es399([string]$doc, [string]$rec) {
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_entrysync") $doc)))
    $l = @()
    foreach ($r in ($t -split "\|RECORD=" | Select-Object -Skip 1)) {
        $x = (($r -split [char]0)[0]) + "|"
        if ($x.StartsWith($rec) -and ($x -match "\|Name=([^|]*)\|")) {
            $n = $Matches[1]
            if ($x -match "\|IOType=([^|]*)\|") { $l += "$n $($Matches[1])" } else { $l += "$n 0" }
        }
    }
    return (($l | Sort-Object) -join ",")
}
$es399Saved = ((Get-Es399 "Child.SchDoc" "18|") -eq "IN_POS 1,LIN_TX 2,SIG 3") -and ((Get-Es399 "Top.SchDoc" "16|") -eq "IN_POS 1,LIN_TX 2,SIG 3")
$entrysyncOk = $es399Saved -and ($ues399.ok -eq $true) -and ($ues399.steps_done -eq $ues399.steps_total)
$sheetsOk = $sheetsOk -and $entrysyncOk; Note-Sheets 'install_test.ps1 Q-399 entrysyncOk'
Write-Host "Q-399 entrysync saved=$es399Saved $($ues399.steps_done) / $($ues399.steps_total)"
# QUEUE Q-493: makepcblib - Make PCB Library: Demo.PcbLib with the two footprints of the board, in the project once
$umf493 = Read-Json (Join-Path $Out "ui_script_makepcblib.json")
function Get-Mf493([string]$file, [string]$text) {
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_makepcblib") $file)))
    return [regex]::Matches($t, [regex]::Escape($text)).Count
}
$mf493Saved = "$(Get-Mf493 'Demo.PcbLib' '|PATTERN=R0603|') $(Get-Mf493 'Demo.PcbLib' '|PATTERN=MH|') $(Get-Mf493 'Demo.PrjPcb' 'DocumentPath=Demo.PcbLib')"
$makepcblibOk = ($mf493Saved -eq "1 1 1") -and ($umf493.ok -eq $true) -and ($umf493.steps_done -eq $umf493.steps_total)
$sheetsOk = $sheetsOk -and $makepcblibOk; Note-Sheets 'install_test.ps1 Q-493 makepcblibOk'
Write-Host "Q-493 makepcblib saved=$mf493Saved $($umf493.steps_done) / $($umf493.steps_total)"
# QUEUE Q-382: sheetfrom - a sheet symbol made from Child.SchDoc and the sheet Power.SchDoc made from a sheet symbol
$usf382 = Read-Json (Join-Path $Out "ui_script_sheetfrom.json")
function Get-Sf382([string]$doc, [string]$rec) {
    $f = Join-Path (Join-Path $Out "sample_sheetfrom") $doc
    if (-not (Test-Path $f)) { return "" }
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($f))
    $l = @()
    foreach ($r in ($t -split "\|RECORD=" | Select-Object -Skip 1)) {
        $x = (($r -split [char]0)[0]) + "|"
        if ($x.StartsWith($rec) -and ($x -match "\|Name=([^|]*)\|")) {
            $n = $Matches[1]
            if ($x -match "\|IOType=([^|]*)\|") { $l += "$n $($Matches[1])" } else { $l += "$n 0" }
        }
    }
    return (($l | Sort-Object) -join ",")
}
$sf382Prj = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_sheetfrom") "Demo.PrjPcb"))
$sf382Saved = ((Get-Sf382 "Power.SchDoc" "18|") -eq "IN_POS 1,LIN_TX 2") -and ((Get-Sf382 "Top.SchDoc" "16|") -eq "IN_POS 1,LIN_TX 2,SIG 3") -and $sf382Prj.Contains("DocumentPath=Power.SchDoc")
$sheetfromOk = $sf382Saved -and ($usf382.ok -eq $true) -and ($usf382.steps_done -eq $usf382.steps_total)
$sheetsOk = $sheetsOk -and $sheetfromOk; Note-Sheets 'install_test.ps1 Q-382 sheetfromOk'
Write-Host "Q-382 sheetfrom saved=$sf382Saved $($usf382.steps_done) / $($usf382.steps_total)"
# QUEUE Q-488: makeschlib - Make Schematic Library: Demo.SchLib with the one component of the sheets, in the project once
$uml488 = Read-Json (Join-Path $Out "ui_script_makeschlib.json")
function Get-Ml488([string]$file, [string]$text) {
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_makeschlib") $file)))
    return [regex]::Matches($t, [regex]::Escape($text)).Count
}
$ml488Saved = "$(Get-Ml488 'Demo.SchLib' '|LIBREFERENCE=RES|') $(Get-Ml488 'Demo.SchLib' '|TEXT=R?|') $(Get-Ml488 'Demo.PrjPcb' 'DocumentPath=Demo.SchLib')"
$makeschlibOk = ($ml488Saved -eq "1 1 1") -and ($uml488.ok -eq $true) -and ($uml488.steps_done -eq $uml488.steps_total)
$sheetsOk = $sheetsOk -and $makeschlibOk; Note-Sheets 'install_test.ps1 Q-488 makeschlibOk'
Write-Host "Q-488 makeschlib saved=$ml488Saved $($uml488.steps_done) / $($uml488.steps_total)"
# QUEUE Q-017: wire modes on Top.SchDoc (file units of 10 mil) - 45 Degree End wire with the last segment undone, an
# Any Angle wire and an Auto Wire routed orthogonally round the sheet symbol (100..300 x 400..500)
$uwm17F = Join-Path $Out "ui_script_wiremode.json"
$uwm17 = Read-Json $uwm17F
$wm17Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_wiremode") "Top.SchDoc")))
$wm17Wires = @()
foreach ($wm17R in ($wm17Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $wm17Rec = (($wm17R -split [char]0)[0]) + "|"
    if (-not $wm17Rec.StartsWith("27|")) { continue }
    $wm17N = 0
    if ($wm17Rec -match "(?i)\|LocationCount=(\d+)\|") { $wm17N = [int]$Matches[1] }
    $wm17P = @()
    for ($wm17I = 1; $wm17I -le $wm17N; $wm17I++) {
        $wm17X = 0; $wm17Y = 0
        if ($wm17Rec -match ("(?i)\|X" + $wm17I + "=(-?\d+)\|")) { $wm17X = [int]$Matches[1] }
        if ($wm17Rec -match ("(?i)\|Y" + $wm17I + "=(-?\d+)\|")) { $wm17Y = [int]$Matches[1] }
        $wm17P += ,@($wm17X, $wm17Y)
    }
    $wm17Wires += ,$wm17P
}
$wm17Diag = $false; $wm17Any = $false; $wm17Auto = $false
foreach ($wm17W in $wm17Wires) {
    $wm17S = ($wm17W | ForEach-Object { "$($_[0]),$($_[1])" }) -join ";"
    if ($wm17S -eq "600,600;620,620;650,620") { $wm17Diag = $true }
    if ($wm17S -eq "600,750;670,780") { $wm17Any = $true }
    if ($wm17W.Count -ge 3 -and "$($wm17W[0][0]),$($wm17W[0][1])" -eq "50,450" -and "$($wm17W[-1][0]),$($wm17W[-1][1])" -eq "350,470") {
        $wm17Ok = $true
        for ($wm17I = 1; $wm17I -lt $wm17W.Count; $wm17I++) {
            $wm17A = $wm17W[$wm17I - 1]; $wm17B = $wm17W[$wm17I]
            if (($wm17A[0] -ne $wm17B[0]) -and ($wm17A[1] -ne $wm17B[1])) { $wm17Ok = $false }
            $wm17Cut = ([Math]::Max($wm17A[0], $wm17B[0]) -ge 100) -and ([Math]::Min($wm17A[0], $wm17B[0]) -le 300) -and ([Math]::Max($wm17A[1], $wm17B[1]) -ge 400) -and ([Math]::Min($wm17A[1], $wm17B[1]) -le 500)
            if ($wm17Cut) { $wm17Ok = $false }
        }
        if ($wm17Ok) { $wm17Auto = $true }
    }
}
$wiremodeOk = $wm17Diag -and $wm17Any -and $wm17Auto -and ($uwm17.ok -eq $true) -and ($uwm17.steps_done -eq $uwm17.steps_total)
$sheetsOk = $sheetsOk -and $wiremodeOk; Note-Sheets 'install_test.ps1:1046 $sheetsOk = $sheetsOk -and $wiremodeOk'
Write-Host "Q-017 wiremode $wm17Diag $wm17Any $wm17Auto"
# QUEUE Q-477: wireend on Child.SchDoc (file units of 10 mil) - the wires ended by a pin end, by another wire and by Esc,
# two wires joined at their ends
$uwe477 = Read-Json (Join-Path $Out "ui_script_wireend.json")
$we477Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_wireend") "Child.SchDoc")))
$we477Ends = @()
foreach ($we477R in ($we477Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $we477Rec = (($we477R -split [char]0)[0]) + "|"
    if (-not $we477Rec.StartsWith("27|")) { continue }
    $we477N = 0
    if ($we477Rec -match "(?i)\|LocationCount=(\d+)\|") { $we477N = [int]$Matches[1] }
    $we477P = @()
    foreach ($we477I in 1, $we477N) {
        $we477X = 0; $we477Y = 0
        if ($we477Rec -match "(?i)\|X$we477I=(\d+)\|") { $we477X = [int]$Matches[1] }
        if ($we477Rec -match "(?i)\|Y$we477I=(\d+)\|") { $we477Y = [int]$Matches[1] }
        $we477P += "$we477X,$we477Y"
    }
    $we477Ends += ($we477P -join ";")
}
$we477Saved = ($we477Ends -contains "400,300;300,340") -and ($we477Ends -contains "400,150;400,200") -and ($we477Ends -contains "600,100;650,100") -and ($we477Ends -contains "600,150;700,150") -and ($we477Ends.Count -eq 6)
$wireendOk = $we477Saved -and ($uwe477.ok -eq $true) -and ($uwe477.steps_done -eq $uwe477.steps_total)
$sheetsOk = $sheetsOk -and $wireendOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $wireendOk'
Write-Host "Q-477 wireend $we477Saved $($we477Ends -join ' | ')"
# QUEUE Q-018: auto-junctions with Break Wires At Autojunctions on Top.SchDoc (file units of 10 mil) - stub B's junction
# (no Locked key) cut the SIG wire, stub A was deleted with its junction and the halves joined again
$uaj18F = Join-Path $Out "ui_script_autojunc.json"
$uaj18 = Read-Json $uaj18F
$aj18Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_autojunc") "Top.SchDoc")))
$aj18Auto = @()
$aj18Wires = @()
foreach ($aj18R in ($aj18Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $aj18Rec = (($aj18R -split [char]0)[0]) + "|"
    if ($aj18Rec.StartsWith("29|") -and -not ($aj18Rec -match "(?i)\|Locked=T\|")) {
        $aj18X = 0; $aj18Y = 0
        if ($aj18Rec -match "(?i)\|Location\.X=(-?\d+)\|") { $aj18X = [int]$Matches[1] }
        if ($aj18Rec -match "(?i)\|Location\.Y=(-?\d+)\|") { $aj18Y = [int]$Matches[1] }
        $aj18Auto += "$aj18X,$aj18Y"
    }
    if ($aj18Rec.StartsWith("27|")) {
        $aj18N = 0
        if ($aj18Rec -match "(?i)\|LocationCount=(\d+)\|") { $aj18N = [int]$Matches[1] }
        $aj18P = @()
        for ($aj18I = 1; $aj18I -le $aj18N; $aj18I++) {
            $aj18X = 0; $aj18Y = 0
            if ($aj18Rec -match ("(?i)\|X" + $aj18I + "=(-?\d+)\|")) { $aj18X = [int]$Matches[1] }
            if ($aj18Rec -match ("(?i)\|Y" + $aj18I + "=(-?\d+)\|")) { $aj18Y = [int]$Matches[1] }
            $aj18P += "$aj18X,$aj18Y"
        }
        $aj18Wires += ($aj18P -join ";")
    }
}
$aj18JOk = (($aj18Auto | Sort-Object) -join " ") -eq "450,450"
$aj18WOk = ($aj18Wires -contains "300,450;450,450") -and ($aj18Wires -contains "450,450;500,450") -and ($aj18Wires -contains "450,450;450,350") -and -not ($aj18Wires | Where-Object { $_ -match "(^|;)350,350(;|$)" })
$autojuncOk = $aj18JOk -and $aj18WOk -and ($uaj18.ok -eq $true) -and ($uaj18.steps_done -eq $uaj18.steps_total)
$sheetsOk = $sheetsOk -and $autojuncOk; Note-Sheets 'install_test.ps1:1079 $sheetsOk = $sheetsOk -and $autojuncOk'
Write-Host "Q-018 autojunc $aj18JOk $aj18WOk"
# QUEUE Q-020: R1's designator on Child.SchDoc made Bold + Italic + Underline in Properties (the painter counted each
# style), saved - its FontID entry in the sheet font table has Bold / Italic / Underline - and File > Smart PDF wrote it
# with the embedded bold face of the sheet font (Arimo / Arial Bold, QUEUE Q-055), sheared for italic (text matrix
# c = 0.25 x d), and an underline path right after it
$ufs20F = Join-Path $Out "ui_script_fontstyle.json"
$ufs20 = Read-Json $ufs20F
$fs20Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fontstyle") "Child.SchDoc")))
$fs20Id = "?"
$fs20Hdr = ""
foreach ($fs20R in ($fs20Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $fs20Rec = (($fs20R -split [char]0)[0]) + "|"
    if ($fs20Rec.StartsWith("34|") -and $fs20Rec.Contains("|Text=R1|") -and ($fs20Rec -match "\|FontID=(\d+)\|")) { $fs20Id = $Matches[1] }
    if ($fs20Rec.StartsWith("31|") -and $fs20Hdr -eq "") { $fs20Hdr = $fs20Rec }
}
$fs20FontOk = $fs20Hdr.Contains("|Bold$fs20Id=T|") -and $fs20Hdr.Contains("|Italic$fs20Id=T|") -and $fs20Hdr.Contains("|Underline$fs20Id=T|")
# QUEUE Q-379: an embedded sheet face is a Type0 / Identity-H font - base name, glyph id -> width (/W) and glyph id ->
# text (ToUnicode) of page resource $Res; a text row "<glyph ids> Tj" reads back through that map (as a PDF reader extracts it)
function Get-PdfType0([string]$All, [string]$Res) {
    $r = @{ Base = ""; W = @{}; U = @{} }
    if ($All -notmatch ("/" + $Res + " (\d+) 0 R")) { return $r }
    $o = $Matches[1]
    if ($All -notmatch ("\n" + $o + " 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /(\S+) /Encoding /Identity-H /DescendantFonts \[(\d+) 0 R\] /ToUnicode (\d+) 0 R >>")) { return $r }
    $r.Base = $Matches[1]; $c = $Matches[2]; $u = $Matches[3]
    $wm = [regex]::Match($All, "\n" + $c + " 0 obj\n<<[^\n]*/W \[((?:\s*\d+ \[\d+\])*)\s*\] /CIDToGIDMap")
    if ($wm.Success) {
        foreach ($m in [regex]::Matches($wm.Groups[1].Value, "(\d+) \[(\d+)\]")) { $r.W[[int]$m.Groups[1].Value] = [int]$m.Groups[2].Value }
    }
    $um = [regex]::Match($All, "\n" + $u + " 0 obj\n<< /Length \d+ >>\nstream\n([\s\S]*?)endstream")
    if ($um.Success) {
        foreach ($m in [regex]::Matches($um.Groups[1].Value, "<([0-9A-F]{4})> <([0-9A-F]{4})>")) { $r.U[[Convert]::ToInt32($m.Groups[1].Value, 16)] = [string][char][Convert]::ToInt32($m.Groups[2].Value, 16) }
    }
    return $r
}
function Get-PdfType0Text($Font, [string]$Line) {
    $a = $Line.LastIndexOf("<"); $b = $Line.LastIndexOf("> Tj ET")
    if ($a -lt 0 -or $b -lt $a) { return "" }
    $h = $Line.Substring($a + 1, $b - $a - 1); $t = ""
    for ($i = 0; $i + 4 -le $h.Length; $i += 4) {
        $g = [Convert]::ToInt32($h.Substring($i, 4), 16)
        if ($Font.U.ContainsKey($g)) { $t += $Font.U[$g] } else { $t += "?" }
    }
    return $t
}
# the text of a text row - literal "Tm (text) Tj ET" (base-14 font) or "Tm <glyph ids> Tj ET" (embedded Type0 face,
# read back through its ToUnicode map); $null for any other line (QUEUE Q-379)
$script:PdfT0Cache = @{}
function Get-PdfRowText([string]$All, [string]$Line) {
    if (-not $Line.StartsWith("BT /")) { return $null }
    if ($Line.EndsWith(") Tj ET") -and $Line.Contains(" Tm (")) { $a = $Line.IndexOf(" Tm ("); return $Line.Substring($a + 5, $Line.Length - $a - 5 - 7) }
    if ($Line.EndsWith("> Tj ET") -and $Line.Contains(" Tm <")) {
        $k = "$($All.Length)|$($Line.Split(' ')[1].Substring(1))"
        if (-not $script:PdfT0Cache.ContainsKey($k)) { $script:PdfT0Cache[$k] = Get-PdfType0 $All ($Line.Split(" ")[1].Substring(1)) }
        return (Get-PdfType0Text $script:PdfT0Cache[$k] $Line)
    }
    return $null
}
function Get-PdfType0Row([string]$All, [string]$Text) {
    foreach ($l in ($All -split "\n")) {
        if ($l.StartsWith("BT /T") -and ((Get-PdfType0Text (Get-PdfType0 $All ($l.Split(" ")[1].Substring(1))) $l) -eq $Text)) { return $l }
    }
    return ""
}
$fs20Pdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_fontstyle") "Project Outputs for Demo") "PDF") "Demo.pdf"
$fs20PdfOk = $false
if (Test-Path $fs20Pdf) {
    $fs20All = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($fs20Pdf))
    $fs20L = $fs20All -split "\n"
    $fs20Row = Get-PdfType0Row $fs20All "R1"
    for ($fs20I = 0; $fs20I -lt $fs20L.Count; $fs20I++) {
        if ($fs20Row -ne "" -and $fs20L[$fs20I] -eq $fs20Row) {
            $fs20Tm = ($fs20L[$fs20I] -split " Tf ")[1].Trim().Split(" ")
            $fs20C = [double]::Parse($fs20Tm[2], [System.Globalization.CultureInfo]::InvariantCulture)
            $fs20D = [double]::Parse($fs20Tm[3], [System.Globalization.CultureInfo]::InvariantCulture)
            $fs20Shear = ($fs20D -gt 0) -and ([Math]::Abs($fs20C - 0.25 * $fs20D) -lt 0.001)
            for ($fs20J = $fs20I + 1; $fs20J -le [Math]::Min($fs20I + 3, $fs20L.Count - 1); $fs20J++) {
                if ($fs20L[$fs20J].EndsWith(" l S") -and $fs20Shear) { $fs20PdfOk = $true }
            }
        }
    }
    $fs20PdfOk = $fs20PdfOk -and (($fs20L -join "`n") -match "/BaseFont /(Arimo|Arial)[-\w]*Bold")
}
$fontstyleOk = $fs20FontOk -and $fs20PdfOk -and ($ufs20.ok -eq $true) -and ($ufs20.steps_done -eq $ufs20.steps_total)
$sheetsOk = $sheetsOk -and $fontstyleOk; Note-Sheets 'install_test.ps1:1114 $sheetsOk = $sheetsOk -and $fontstyleOk'
Write-Host "Q-020 fontstyle $fs20FontOk $fs20PdfOk $fs20Id"
# QUEUE Q-021: Edit > Duplicate / Ctrl+R on Child.SchDoc (file units of 10 mil) - two stamped copies of the note at
# 50,50 and 50,150 next to the original at 600,300; R1 duplicated, turned by Space, placed at 450,150 with its own UniqueID
$usd21F = Join-Path $Out "ui_script_sheetdup.json"
$usd21 = Read-Json $usd21F
$sd21Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_sheetdup") "Child.SchDoc")))
$sd21Notes = @()
$sd21Parts = 0
$sd21CopyOk = $false
# Q-466: the texts of the turned copy at their automatic places, level
$sd21Texts = 0
foreach ($sd21R in ($sd21Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $sd21Rec = (($sd21R -split [char]0)[0]) + "|"
    $sd21X = 0; $sd21Y = 0
    if ($sd21Rec -match "(?i)\|Location\.X=(-?\d+)\|") { $sd21X = [int]$Matches[1] }
    if ($sd21Rec -match "(?i)\|Location\.Y=(-?\d+)\|") { $sd21Y = [int]$Matches[1] }
    if ($sd21Rec.StartsWith("28|")) { $sd21Notes += "$sd21X,$sd21Y" }
    if ($sd21Rec.StartsWith("34|") -and $sd21X -eq 430 -and $sd21Y -eq 160 -and $sd21Rec.Contains("|Text=R1|") -and -not $sd21Rec.Contains("|Orientation=")) { $sd21Texts++ }
    if ($sd21Rec.StartsWith("41|") -and $sd21X -eq 430 -and $sd21Y -eq 130 -and $sd21Rec.Contains("|Text=10k|") -and -not $sd21Rec.Contains("|Orientation=")) { $sd21Texts++ }
    if ($sd21Rec.StartsWith("1|")) {
        $sd21Parts++
        if ($sd21X -eq 450 -and $sd21Y -eq 150 -and $sd21Rec.Contains("|Orientation=1|") -and ($sd21Rec -match "\|UniqueID=([^|]+)\|") -and $Matches[1] -ne "ABCDEFGH") { $sd21CopyOk = $true }
    }
}
$sd21NotesOk = (($sd21Notes | Sort-Object) -join " ") -eq "50,150 50,50 600,300"
$sheetdupOk = $sd21NotesOk -and ($sd21Parts -eq 2) -and $sd21CopyOk -and ($sd21Texts -eq 2) -and ($usd21.ok -eq $true) -and ($usd21.steps_done -eq $usd21.steps_total)
$sheetsOk = $sheetsOk -and $sheetdupOk; Note-Sheets 'install_test.ps1:1137 $sheetsOk = $sheetsOk -and $sheetdupOk'
Write-Host "Q-021 sheetdup $sd21NotesOk $sd21Parts $sd21CopyOk $sd21Texts"
# QUEUE Q-056: Place > Power Port GND / VCC presets + Properties > Style on Child.SchDoc (file units of 10 mil) - GND at
# 500,150 pointing down (Orientation=3) changed to Earth (Style=6), VCC at 580,150 Bar (Style=2) pointing up (Orientation=1)
$upw56F = Join-Path $Out "ui_script_pwrstyle.json"
$upw56 = Read-Json $upw56F
$pw56Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pwrstyle") "Child.SchDoc")))
$pw56Gnd = $false
$pw56Vcc = $false
foreach ($pw56R in ($pw56Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $pw56Rec = (($pw56R -split [char]0)[0]) + "|"
    if (-not $pw56Rec.StartsWith("17|")) { continue }
    $pw56X = 0; $pw56Y = 0
    if ($pw56Rec -match "(?i)\|Location\.X=(-?\d+)\|") { $pw56X = [int]$Matches[1] }
    if ($pw56Rec -match "(?i)\|Location\.Y=(-?\d+)\|") { $pw56Y = [int]$Matches[1] }
    if ($pw56X -eq 500 -and $pw56Y -eq 150 -and $pw56Rec.Contains("|Text=GND|") -and $pw56Rec.Contains("|Style=6|") -and $pw56Rec.Contains("|Orientation=3|")) { $pw56Gnd = $true }
    if ($pw56X -eq 580 -and $pw56Y -eq 150 -and $pw56Rec.Contains("|Text=VCC|") -and $pw56Rec.Contains("|Style=2|") -and $pw56Rec.Contains("|Orientation=1|")) { $pw56Vcc = $true }
}
$pwrstyleOk = $pw56Gnd -and $pw56Vcc -and ($upw56.ok -eq $true) -and ($upw56.steps_done -eq $upw56.steps_total)
$sheetsOk = $sheetsOk -and $pwrstyleOk; Note-Sheets 'install_test.ps1:1156 $sheetsOk = $sheetsOk -and $pwrstyleOk'
Write-Host "Q-056 pwrstyle $pw56Gnd $pw56Vcc"
# QUEUE Q-069 (milestone M1): the m1_small_board scenario built M1\M1.PrjPcb beside the sample with Sheet1.SchDoc (20 RES
# R1..R20 in a 4 x 5 grid, 16 wires, the net labels NetLabel2..4 left after the jump + Delete, GND at x 130 / VCC at x 450
# on rows 450 / 360 / 270 / 180 - file units of 10 mil) and PCB1.PcbDoc, both in the project; the report's
# "M1 step <n> PASS / BLOCKED <Q-id>" lines become M1_status.md (one line per step, FAIL for a step not reached)
$um1F = Join-Path $Out "ui_script_m1_small_board.json"
$um1 = Read-Json $um1F
# the step names carry non-ASCII characters (dash, menu arrows): read the report again as UTF-8 (Get-Content in Windows
# PowerShell 5.1 reads the ANSI code page)
$um1 = [System.IO.File]::ReadAllText($um1F, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
$m1Dir = Join-Path (Join-Path $Out "sample_m1") "M1"
$m1Sch = Join-Path $m1Dir "Sheet1.SchDoc"
$m1Text = if (Test-Path $m1Sch) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($m1Sch)) } else { "" }
$m1Res = @(); $m1Des = @(); $m1DesAt = @(); $m1Lbl = @(); $m1Pp = @(); $m1Wires = 0
foreach ($m1R in ($m1Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $m1Rec = (($m1R -split [char]0)[0]) + "|"
    $m1X = if ($m1Rec -match "(?i)\|Location\.X=(-?\d+)\|") { [int]$Matches[1] } else { 0 }
    $m1Y = if ($m1Rec -match "(?i)\|Location\.Y=(-?\d+)\|") { [int]$Matches[1] } else { 0 }
    $m1T = if ($m1Rec -match "(?i)\|Text=([^|]*)\|") { $Matches[1] } else { "" }
    if ($m1Rec.StartsWith("1|") -and ($m1Rec -match "(?i)\|LibReference=RES\|")) { $m1Res += "$m1X/$m1Y" }
    if ($m1Rec.StartsWith("34|")) { $m1Des += $m1T; $m1DesAt += ,@($m1T, $m1X, $m1Y) }
    if ($m1Rec.StartsWith("25|")) { $m1Lbl += $m1T }
    if ($m1Rec.StartsWith("17|")) { $m1Pp += "$m1T/$m1X/$m1Y" }
    if ($m1Rec.StartsWith("27|")) { $m1Wires += 1 }
}
$m1ResWant = @(foreach ($x in 150, 220, 290, 360, 430) { foreach ($y in 450, 360, 270, 180) { "$x/$y" } })
$m1PpWant = @(foreach ($y in 450, 360, 270, 180) { "GND/130/$y"; "VCC/450/$y" })
$m1ResOk = (($m1Res | Sort-Object) -join ",") -eq (($m1ResWant | Sort-Object) -join ",")
$m1DesOk = (($m1Des | Sort-Object) -join ",") -eq ((1..20 | ForEach-Object { "R$_" } | Sort-Object) -join ",")
# Q-070 (M1 step 4, Annotate with Up Then Across): the designator next to the resistor in column c (x 150 .. 430) and
# row r from the bottom (y 180 .. 450) is R(4c + r + 1)
$m1Xs = @(150, 220, 290, 360, 430); $m1Ys = @(180, 270, 360, 450)
$m1Ann = @(foreach ($m1D in $m1DesAt) {
    $m1Best = $null; $m1BestD = [int]::MaxValue
    foreach ($m1Q in $m1Res) {
        $m1Qx = [int]($m1Q -split "/")[0]; $m1Qy = [int]($m1Q -split "/")[1]
        $m1Dist = [Math]::Abs($m1Qx - $m1D[1]) + [Math]::Abs($m1Qy - $m1D[2])
        if ($m1Dist -lt $m1BestD) { $m1BestD = $m1Dist; $m1Best = @($m1Qx, $m1Qy) }
    }
    if ($m1Best) { "$($m1D[0])@$($m1Best[0])/$($m1Best[1])" }
})
$m1AnnWant = @(for ($m1C = 0; $m1C -lt 5; $m1C++) { for ($m1Rw = 0; $m1Rw -lt 4; $m1Rw++) { "R$(4 * $m1C + $m1Rw + 1)@$($m1Xs[$m1C])/$($m1Ys[$m1Rw])" } })
$m1DesOk = $m1DesOk -and ((($m1Ann | Sort-Object) -join ",") -eq (($m1AnnWant | Sort-Object) -join ","))
$m1LblOk = (($m1Lbl | Sort-Object) -join ",") -eq "NetLabel2,NetLabel3,NetLabel4"
$m1PpOk = (($m1Pp | Sort-Object) -join ",") -eq (($m1PpWant | Sort-Object) -join ",")
$m1PrjF = Join-Path $m1Dir "M1.PrjPcb"
$m1Prj = if (Test-Path $m1PrjF) { [System.IO.File]::ReadAllText($m1PrjF) } else { "" }
$m1PrjOk = $m1Prj.Contains("DocumentPath=Sheet1.SchDoc`r`n") -and $m1Prj.Contains("DocumentPath=PCB1.PcbDoc`r`n") -and (Test-Path (Join-Path $m1Dir "PCB1.PcbDoc"))
# Q-071 (M1 step 10): the 0.5 mm grid and the two pads at (2000,2000) / (2500,2000) mil snapped to 0.5 mm = (51, 51) /
# (63.5, 51) mm, Multi-Layer (74 at 13 bytes before X / Y)
$m1PcbF = Join-Path $m1Dir "PCB1.PcbDoc"
$m1PcbB = if (Test-Path $m1PcbF) { [System.IO.File]::ReadAllBytes($m1PcbF) } else { [byte[]]@() }
$m1PcbS = [System.Text.Encoding]::GetEncoding(28591).GetString($m1PcbB)
$m1PadOk = $m1PcbS.Contains("|GR0_GSX=196850.393701|")
foreach ($m1Px in 20078740, 25000000) {
    $m1Hit = $false; $m1I = $m1PcbS.IndexOf((Get-I32Pattern @($m1Px, 20078740)), [System.StringComparison]::Ordinal)
    while ($m1I -ge 0) { if (($m1I -ge 13) -and ($m1PcbB[$m1I - 13] -eq 74)) { $m1Hit = $true }; $m1I = $m1PcbS.IndexOf((Get-I32Pattern @($m1Px, 20078740)), $m1I + 1, [System.StringComparison]::Ordinal) }
    $m1PadOk = $m1PadOk -and $m1Hit
}
# Q-043 (M1 step 7): Design > Board Shape > Redefine Board Shape - the board record's outline is 50 x 40 mm at (40, 40) mm
$m1ShapeRec = Get-Q43BoardRecord $m1PcbF
$m1ShapeOk = $m1ShapeRec.Contains("|VX0=1574.8031mil|VY0=1574.8031mil|") -and $m1ShapeRec.Contains("|VX1=3543.3071mil|VY1=1574.8031mil|") -and $m1ShapeRec.Contains("|VX2=3543.3071mil|VY2=3149.6063mil|") -and $m1ShapeRec.Contains("|VX3=1574.8031mil|VY3=3149.6063mil|") -and (-not $m1ShapeRec.Contains("|VX5="))
# Q-044 (M1 step 6): the 20 resistors transferred through the Engineering Change Order window - 20 component records
# with footprint R0603 of Sample.PcbLib, each linked to its sheet part, and 18 nets
$m1EcoFp = ([regex]::Matches($m1PcbS, [regex]::Escape("|PATTERN=R0603|"))).Count
$m1EcoLib = ([regex]::Matches($m1PcbS, [regex]::Escape("|SOURCEFOOTPRINTLIBRARY=Sample.PcbLib|"))).Count
$m1EcoUids = @([regex]::Matches($m1PcbS, "\|SOURCEUNIQUEID=\\([A-Z]{8})\|") | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique)
$m1EcoNets = ([regex]::Matches($m1PcbS, [regex]::Escape("|NAME="))).Count
$m1EcoOk = ($m1EcoFp -eq 20) -and ($m1EcoLib -eq 20) -and ($m1EcoUids.Count -eq 20) -and ($m1EcoNets -ge 18)
$m1SavedOk = $m1ResOk -and $m1DesOk -and ($m1Wires -eq 16) -and $m1LblOk -and $m1PpOk -and $m1PrjOk -and $m1PadOk -and $m1EcoOk -and $m1ShapeOk
$m1Ok = $m1SavedOk -and ($um1.ok -eq $true) -and ($um1.steps_done -eq $um1.steps_total)
$sheetsOk = $sheetsOk -and $m1Ok; Note-Sheets 'install_test.ps1:1228 $sheetsOk = $sheetsOk -and $m1Ok'
$m1Dash = [string][char]0x2013
# Q-072: step 16 = m1_autosave (auto-saved PCB1, then a kill) + m1_recover (restores it and logs step 16) - their
# steps count for the status table too; saved: PCB1.PcbDoc has the third pad (3000,2000) mil -> (76, 51) mm and the
# replaced file is kept as .tracetium-recovery\PCB1.PcbDoc.before-restore
$um1aF = Join-Path $Out "ui_script_m1_autosave.json"
$um1a = [System.IO.File]::ReadAllText($um1aF, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
$um1rF = Join-Path $Out "ui_script_m1_recover.json"
$um1r = [System.IO.File]::ReadAllText($um1rF, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
$m1rBackup = Test-Path (Join-Path (Join-Path $m1Dir ".tracetium-recovery") "PCB1.PcbDoc.before-restore")
$m1rPad = $false
$m1rI = $m1PcbS.IndexOf((Get-I32Pattern @(29921260, 20078740)), [System.StringComparison]::Ordinal)
while ($m1rI -ge 0) { if (($m1rI -ge 13) -and ($m1PcbB[$m1rI - 13] -eq 74)) { $m1rPad = $true }; $m1rI = $m1PcbS.IndexOf((Get-I32Pattern @(29921260, 20078740)), $m1rI + 1, [System.StringComparison]::Ordinal) }
$m1rOk = $m1rBackup -and $m1rPad -and ($um1a.ok -eq $true) -and ($um1a.steps_done -eq $um1a.steps_total) -and ($um1r.ok -eq $true) -and ($um1r.steps_done -eq $um1r.steps_total)
$sheetsOk = $sheetsOk -and $m1rOk; Note-Sheets 'install_test.ps1:1242 $sheetsOk = $sheetsOk -and $m1rOk'
Write-Host "Q-072 m1_recover $m1rBackup $m1rPad"
$m1Steps = @($um1.steps) + @($um1a.steps) + @($um1r.steps)
$m1Fail = "step not reached"
foreach ($m1St in $m1Steps) { if (-not $m1St.ok) { $m1Fail = "$($m1St.path): $($m1St.detail)"; break } }
$m1Lines = @()
foreach ($m1N in 1..16) {
    $m1Hit = $null
    foreach ($m1St in $m1Steps) {
        if ($m1St.ok -and ($m1St.path -match ("^M1 step " + $m1N + " (PASS|BLOCKED \S+) " + $m1Dash + " (.*)$"))) { $m1Hit = @($Matches[1], $Matches[2]); break }
    }
    if ($m1Hit) { $m1Lines += "| $m1N | $($m1Hit[0]) | $($m1Hit[1]) |" } else { $m1Lines += "| $m1N | FAIL | $m1Fail |" }
}
$m1When = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm'Z'")
$m1Head = "# M1 status " + $m1Dash + " build $($um1.version) ($($um1.os)), $m1When, saved files $(if ($m1SavedOk) { 'OK' } else { 'FAIL' })"
[System.IO.File]::WriteAllText((Join-Path $Out "M1_status.md"), ((@($m1Head, "", "| # | state | step |", "|---|---|---|") + $m1Lines) -join "`n") + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Q-069 m1_small_board $m1ResOk $m1DesOk $m1Wires $m1LblOk $m1PpOk $m1PrjOk $m1PadOk"
# QUEUE Q-071: boardgrid - the saved board record holds the 0.5 mm global grid (GR1_GSX = 0.5 mm in 1e-4 mil; GR<n> in
# priority order as RefEDA writes them, N-055: the global grid last) and the local grid "New Cartesian Grid" (GR0_), Pads6 the two new pads: a second Multi-Layer (74) pad at the GND pad (300,900)
# mil on net index 0 (GND) and one at (30,10) mm; geometry block: layer byte 13 and net u16 10 bytes before X / Y
$ubgF = Join-Path $Out "ui_script_boardgrid.json"
$ubg = Read-Json $ubgF
$bgB = [System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_boardgrid") "Demo.PcbDoc"))
$bgS = [System.Text.Encoding]::GetEncoding(28591).GetString($bgB)
function Get-BgPads([string]$pat, [bool]$gnd) {
    $n = 0; $i = $bgS.IndexOf($pat, [System.StringComparison]::Ordinal)
    while ($i -ge 0) {
        if (($i -ge 13) -and ($bgB[$i - 13] -eq 74) -and ((-not $gnd) -or ([System.BitConverter]::ToUInt16($bgB, $i - 10) -eq 0))) { $n += 1 }
        $i = $bgS.IndexOf($pat, $i + 1, [System.StringComparison]::Ordinal)
    }
    $n
}
$bgGnd = Get-BgPads (Get-I32Pattern @(3000000, 9000000)) $true
$bgNew = Get-BgPads (Get-I32Pattern @(11811024, 3937008)) $false
$bgOk = $bgS.Contains("|GR1_GSX=196850.393701|") -and $bgS.Contains("|GR0_NAME=New Cartesian Grid|") -and ($bgGnd -eq 2) -and ($bgNew -eq 1)
$sheetsOk = $sheetsOk -and $bgOk -and ($ubg.ok -eq $true) -and ($ubg.steps_done -eq $ubg.steps_total); Note-Sheets 'install_test.ps1:1277 $sheetsOk = $sheetsOk -and $bgOk -and ($ubg.ok -eq $true) -and ($ubg.steps_done -eq $ubg.steps_total)'
Write-Host "Q-071 boardgrid $bgOk $bgGnd $bgNew"
# QUEUE Q-075: boardguides - the saved board record holds the polar grid (GR0_TYPE=PolarGrid, RSTEP 2 mm =
# 787402 file units after the pick on the 0.1 mm grid), the one guide left (GU0 horizontal line, no GU1), the global
# grid at 0.5 mm with its fine level drawn as Lines (DRAWMODE 0); R1's Components6 record a rotation between 200 and
# 230 degrees (dropped at (28,22) mm, turned along the radius from the polar origin (40,30) mm: about 214); Pads6 one
# Multi-Layer pad at (12, 7.3) mm (on the guide)
$ugdF = Join-Path $Out "ui_script_boardguides.json"
$ugd = Read-Json $ugdF
$gdB = [System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_boardguides") "Demo.PcbDoc"))
$gdS = [System.Text.Encoding]::GetEncoding(28591).GetString($gdB)
$gdRs = [regex]::Match($gdS, '\|GR0_RSTEP=([0-9.]+)\|')
$gdRsOk = $gdRs.Success -and ([double]::Parse($gdRs.Groups[1].Value, [System.Globalization.CultureInfo]::InvariantCulture) -ge 787400.0) -and ([double]::Parse($gdRs.Groups[1].Value, [System.Globalization.CultureInfo]::InvariantCulture) -le 787404.0)
$gdRec = [regex]::Match($gdS, '[^\x00]*\|SOURCEDESIGNATOR=R1\|[^\x00]*')
$gdR1 = if ($gdRec.Success) { [regex]::Match($gdRec.Value, '\|ROTATION=\s?([0-9.E+\-]+)\|') } else { [regex]::Match('', 'x') }
$gdRot = if ($gdR1.Success) { [double]::Parse($gdR1.Groups[1].Value, [System.Globalization.CultureInfo]::InvariantCulture) } else { -1.0 }
$gdPat = Get-I32Pattern @(4724409, 2874016)
$gdPad = 0; $gi = $gdS.IndexOf($gdPat, [System.StringComparison]::Ordinal)
while ($gi -ge 0) { if (($gi -ge 13) -and ($gdB[$gi - 13] -eq 74)) { $gdPad += 1 }; $gi = $gdS.IndexOf($gdPat, $gi + 1, [System.StringComparison]::Ordinal) }
$gdOk = $gdS.Contains("|GR0_TYPE=PolarGrid|") -and $gdRsOk -and $gdS.Contains("|GU0_TYPE=Line|") -and $gdS.Contains("|GU0_X1=-99999mil|") -and $gdS.Contains("|GU0_X2=99999mil|") -and (-not $gdS.Contains("|GU1_")) -and $gdS.Contains("|GR1_GSX=196850.393701|") -and $gdS.Contains("|GR1_DRAWMODE=0|") -and ($gdRot -gt 200.0) -and ($gdRot -lt 230.0) -and ($gdPad -eq 1)
$sheetsOk = $sheetsOk -and $gdOk -and ($ugd.ok -eq $true) -and ($ugd.steps_done -eq $ugd.steps_total); Note-Sheets 'install_test.ps1:1297 $sheetsOk = $sheetsOk -and $gdOk -and ($ugd.ok -eq $true) -and ($ugd.steps_done -eq $ugd.steps_total)'
Write-Host "Q-075 boardguides $gdOk $gdRot $gdPad"
# QUEUE Q-055: R1's designator on Child.SchDoc (sheet font Arial) set to Properties > Font Times New Roman (the ui-script
# checked the face drawn and its width against the embedded face), saved - its FontID entry names Times New Roman - and
# File > Smart PDF set R1 with an embedded TrueType face (Tinos / Times New Roman, FontFile2, Times digit width 500)
$usf55F = Join-Path $Out "ui_script_sheetfont.json"
$usf55 = Read-Json $usf55F
$sf55Text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_sheetfont") "Child.SchDoc")))
$sf55Id = "?"
$sf55Hdr = ""
foreach ($sf55R in ($sf55Text -split "\|RECORD=" | Select-Object -Skip 1)) {
    $sf55Rec = (($sf55R -split [char]0)[0]) + "|"
    if ($sf55Rec.StartsWith("34|") -and $sf55Rec.Contains("|Text=R1|") -and ($sf55Rec -match "\|FontID=(\d+)\|")) { $sf55Id = $Matches[1] }
    if ($sf55Rec.StartsWith("31|") -and $sf55Hdr -eq "") { $sf55Hdr = $sf55Rec }
}
$sf55FontOk = $sf55Hdr.Contains("|FontName$sf55Id=Times New Roman|")
$sf55Pdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_sheetfont") "Project Outputs for Demo") "PDF") "Demo.pdf"
$sf55PdfOk = $false
$sf55Base = ""
if (Test-Path $sf55Pdf) {
    $sf55All = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($sf55Pdf))
    $sf55Line = Get-PdfType0Row $sf55All "R1"
    if ($sf55Line -ne "") {
        $sf55F = Get-PdfType0 $sf55All ($sf55Line.Split(" ")[1].Substring(1))
        $sf55Base = $sf55F.Base
        $sf55Digits = $true
        foreach ($d in "0123456789".ToCharArray()) {
            $dg = @($sf55F.U.Keys | Where-Object { $sf55F.U[$_] -eq [string]$d }) | Select-Object -First 1
            if ($null -eq $dg -or -not $sf55F.W.ContainsKey($dg) -or $sf55F.W[$dg] -ne 500) { $sf55Digits = $false }
        }
        $sf55PdfOk = ($sf55Base.StartsWith("Tinos") -or $sf55Base.StartsWith("TimesNewRoman")) -and $sf55All.Contains("/FontFile2 ") -and $sf55Digits
    }
}
$sheetfontOk = $sf55FontOk -and $sf55PdfOk -and ($usf55.ok -eq $true) -and ($usf55.steps_done -eq $usf55.steps_total)
$sheetsOk = $sheetsOk -and $sheetfontOk; Note-Sheets 'install_test.ps1:1333 $sheetsOk = $sheetsOk -and $sheetfontOk'
Write-Host "Q-055 sheetfont $sf55FontOk $sf55PdfOk $sf55Id $sf55Base"
# RUNBOOK §4g gap 12: Esc closes every dialog and not the placement tool behind it
$sampleDl = Join-Path $Out "sample_dialogs"
$udlF = Join-Path $Out "ui_script_dialogs.json"
$udl = Read-Json $udlF
$sheetsOk = $sheetsOk -and ($udl.ok -eq $true) -and ($udl.steps_done -eq $udl.steps_total); Note-Sheets 'install_test.ps1:1339 $sheetsOk = $sheetsOk -and ($udl.ok -eq $true) -and ($udl.steps_done -eq $udl.steps_total)'
# RUNBOOK §4g gap 8: board Place › Dimension › Linear (menu + P, D, L, Space), saved: 2 Dimensions6 records, one
# vertical (text at 90°), both with free-point references
$samplePd = Join-Path $Out "sample_placedim"
$updF = Join-Path $Out "ui_script_placedim.json"
$upd = Read-Json $updF
$pdText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePd "Demo.PcbDoc")))
$pdDims = ([regex]::Matches($pdText, [regex]::Escape("|DIMENSIONKIND=1|"))).Count
$pdVert = ([regex]::Matches($pdText, [regex]::Escape("|TEXT1ANGLE= 9.00000000000000E+0001|"))).Count
$pdFree = ([regex]::Matches($pdText, [regex]::Escape("|REFERENCE0OBJECTSTRING=NoObject|"))).Count
$placedimOk = ($pdDims -eq 2) -and ($pdVert -eq 1) -and ($pdFree -eq 2)
$sheetsOk = $sheetsOk -and ($upd.ok -eq $true) -and ($upd.steps_done -eq $upd.steps_total) -and $placedimOk; Note-Sheets 'install_test.ps1:1350 $sheetsOk = $sheetsOk -and ($upd.ok -eq $true) -and ($upd.steps_done -eq $upd.steps_total) -and $placedimOk'
# RUNBOOK §4g gap 8e: board dimensions selected by click / frame and deleted (Delete, Edit › Delete), saved – no
# Dimensions6 record left in the saved file
$sampleDe = Join-Path $Out "sample_dimedit"
$udeF = Join-Path $Out "ui_script_dimedit.json"
$ude = Read-Json $udeF
$deText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleDe "Demo.PcbDoc")))
$deDims = ([regex]::Matches($deText, [regex]::Escape("|DIMENSIONKIND="))).Count
$sheetsOk = $sheetsOk -and ($ude.ok -eq $true) -and ($ude.steps_done -eq $ude.steps_total) -and ($deDims -eq 0); Note-Sheets 'install_test.ps1:1358 $sheetsOk = $sheetsOk -and ($ude.ok -eq $true) -and ($ude.steps_done -eq $ude.steps_total) -and ($deDims -eq 0'
# RUNBOOK §4g gap 8e slice 2: a board dimension dragged + Ctrl+Right nudged, saved – X1 10.2 mm, Y1 26.6 mm in the saved
# record (keys near the record start only: the compound file may split a record across sectors)
$sampleDm = Join-Path $Out "sample_dimmove"
$udmF = Join-Path $Out "ui_script_dimmove.json"
$udm = Read-Json $udmF
$dmText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleDm "Demo.PcbDoc")))
$dmAt = $dmText.IndexOf("|DIMENSIONKIND=1|")
$dmText = if ($dmAt -ge 0) { $dmText.Substring($dmAt, [math]::Min(4000, $dmText.Length - $dmAt)) } else { "" }
function Get-DimMm($key) { $m = [regex]::Match($dmText, "\|" + $key + "=(-?[0-9.]+)mil\|"); if ($m.Success) { [double]::Parse($m.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture) * 0.0254 } else { $null } }
$dmX1 = Get-DimMm "X1"; $dmY1 = Get-DimMm "Y1"
$dimmoveOk = ($null -ne $dmX1) -and ($null -ne $dmY1) -and ([math]::Abs($dmX1 - 10.2) -lt 0.01) -and ([math]::Abs($dmY1 - 26.6) -lt 0.01)
$sheetsOk = $sheetsOk -and ($udm.ok -eq $true) -and ($udm.steps_done -eq $udm.steps_total) -and $dimmoveOk; Note-Sheets 'install_test.ps1:1370 $sheetsOk = $sheetsOk -and ($udm.ok -eq $true) -and ($udm.steps_done -eq $udm.steps_total) -and $dimmoveOk'
# RUNBOOK §4g gaps 8b / 8c slice 1: a free fill + string frame-selected, dragged + Ctrl+Right nudged, saved – the fill
# corners (250,1000)-(450,1100) mil + 2.6 mm / -1.3 mm within 0.15 mm (59055 units), nothing left at the placed position
$sampleFm = Join-Path $Out "sample_freemove"
$ufmF = Join-Path $Out "ui_script_freemove.json"
$ufm = Read-Json $ufmF
$fmBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleFm "Demo.PcbDoc"))
$fmHits = @{ "moved" = 0; "old" = 0 }
$fmWant = @{ "moved" = @(3523622, 9488189, 5523622, 10488189); "old" = @(2500000, 10000000, 4500000, 11000000) }
for ($i = 0; $i -le $fmBytes.Length - 16; $i++) {
  $q = @([BitConverter]::ToInt32($fmBytes, $i), [BitConverter]::ToInt32($fmBytes, $i + 4), [BitConverter]::ToInt32($fmBytes, $i + 8), [BitConverter]::ToInt32($fmBytes, $i + 12))
  foreach ($k in @("moved", "old")) {
    $w = $fmWant[$k]; $near = $true
    for ($j = 0; $j -lt 4; $j++) { if ([math]::Abs([long]$q[$j] - [long]$w[$j]) -gt 59055) { $near = $false; break } }
    if ($near) { $fmHits[$k]++ }
  }
}
$freemoveOk = ($fmHits["moved"] -eq 1) -and ($fmHits["old"] -eq 0)
$sheetsOk = $sheetsOk -and ($ufm.ok -eq $true) -and ($ufm.steps_done -eq $ufm.steps_total) -and $freemoveOk; Note-Sheets 'install_test.ps1:1388 $sheetsOk = $sheetsOk -and ($ufm.ok -eq $true) -and ($ufm.steps_done -eq $ufm.steps_total) -and $freemoveOk'
# RUNBOOK §4g gap 8b slice 2: a free fill edited in Properties (Corner 2 X, Rotation), saved – corners (6.3, 25.4) /
# (12.4, 27.9) mm as i32 (1e-4 mil, within 0.1 mm) directly followed by the rotation f64 30.0
$sampleFp = Join-Path $Out "sample_fillprops"
$ufpF = Join-Path $Out "ui_script_fillprops.json"
$ufp = Read-Json $ufpF
$fpBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleFp "Demo.PcbDoc"))
$fpWant = @(2480315, 10000000, 4881890, 10984252)
$fpHits = 0
for ($i = 16; $i -le $fpBytes.Length - 8; $i++) {
  if ([BitConverter]::ToDouble($fpBytes, $i) -ne 30.0) { continue }
  $near = $true
  for ($j = 0; $j -lt 4; $j++) { if ([math]::Abs([long][BitConverter]::ToInt32($fpBytes, $i - 16 + 4 * $j) - [long]$fpWant[$j]) -gt 39370) { $near = $false; break } }
  if ($near) { $fpHits++ }
}
$fillpropsOk = ($fpHits -eq 1)
$sheetsOk = $sheetsOk -and ($ufp.ok -eq $true) -and ($ufp.steps_done -eq $ufp.steps_total) -and $fillpropsOk; Note-Sheets 'install_test.ps1:1404 $sheetsOk = $sheetsOk -and ($ufp.ok -eq $true) -and ($ufp.steps_done -eq $ufp.steps_total) -and $fillpropsOk'
# RUNBOOK §4g gap 8c slice 2: a free string edited in Properties (Text, Height, Rotation, Mirror), saved – rotation f64
# 90.0 with the height i32 800000 (80 mil) 6 bytes before it and the mirror byte 1 right after it; text REV-B saved
$sampleSp = Join-Path $Out "sample_strprops"
$uspF = Join-Path $Out "ui_script_strprops.json"
$usp = Read-Json $uspF
$spBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleSp "Demo.PcbDoc"))
$spHits = 0
for ($i = 6; $i -le $spBytes.Length - 9; $i++) {
  if ([BitConverter]::ToDouble($spBytes, $i) -ne 90.0) { continue }
  if (([BitConverter]::ToInt32($spBytes, $i - 6) -eq 800000) -and ($spBytes[$i + 8] -eq 1)) { $spHits++ }
}
$spText = [System.Text.Encoding]::ASCII.GetString($spBytes).Contains("REV-B")
$strpropsOk = ($spHits -eq 1) -and $spText
$sheetsOk = $sheetsOk -and ($usp.ok -eq $true) -and ($usp.steps_done -eq $usp.steps_total) -and $strpropsOk; Note-Sheets 'install_test.ps1:1418 $sheetsOk = $sheetsOk -and ($usp.ok -eq $true) -and ($usp.steps_done -eq $usp.steps_total) -and $strpropsOk'
# RUNBOOK §4g gap 8c slice 3: Place › String placement keys (Space, Space, Shift+Space, X) – saved record rotation f64 90.0
# directly followed by the mirror byte 1
$sampleSk = Join-Path $Out "sample_strkeys"
$uskF = Join-Path $Out "ui_script_strkeys.json"
$usk = Read-Json $uskF
$skBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleSk "Demo.PcbDoc"))
$skHits = 0
for ($i = 6; $i -le $skBytes.Length - 9; $i++) {
  if (([BitConverter]::ToDouble($skBytes, $i) -eq 90.0) -and ($skBytes[$i + 8] -eq 1)) { $skHits++ }
}
$strkeysOk = ($skHits -eq 1)
$sheetsOk = $sheetsOk -and ($usk.ok -eq $true) -and ($usk.steps_done -eq $usk.steps_total) -and $strkeysOk; Note-Sheets 'install_test.ps1:1430 $sheetsOk = $sheetsOk -and ($usk.ok -eq $true) -and ($usk.steps_done -eq $usk.steps_total) -and $strkeysOk'
# RUNBOOK §4g gap 8c slice 4: F2 in-place edit of a board string (text INPL-7 saved) + numpad + while placing
$sampleSi = Join-Path $Out "sample_strinplace"
$uspiF = Join-Path $Out "ui_script_strinplace.json"
$uspi = Read-Json $uspiF
$siBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleSi "Demo.PcbDoc"))
$strinplaceOk = [System.Text.Encoding]::ASCII.GetString($siBytes).Contains("INPL-7")
$sheetsOk = $sheetsOk -and ($uspi.ok -eq $true) -and ($uspi.steps_done -eq $uspi.steps_total) -and $strinplaceOk; Note-Sheets 'install_test.ps1:1437 $sheetsOk = $sheetsOk -and ($uspi.ok -eq $true) -and ($uspi.steps_done -eq $uspi.steps_total) -and $strinplace'
# RUNBOOK §4g gap 8b slice 3: a free fill resized by its corner handle – saved corners (500,1000) / (800,1200) mil as
# i32 (1e-4 mil) within 0.1 mm
$sampleFr = Join-Path $Out "sample_fillresize"
$ufrF = Join-Path $Out "ui_script_fillresize.json"
$ufr = Read-Json $ufrF
$frBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleFr "Demo.PcbDoc"))
$frWant = @(5000000, 10000000, 8000000, 12000000)
$frHits = 0
for ($i = 0; $i -le $frBytes.Length - 16; $i++) {
  $okc = $true
  for ($j = 0; $j -lt 4; $j++) { if ([Math]::Abs([BitConverter]::ToInt32($frBytes, $i + 4 * $j) - $frWant[$j]) -gt 39370) { $okc = $false; break } }
  if ($okc) { $frHits++ }
}
$fillresizeOk = ($frHits -eq 1)
$sheetsOk = $sheetsOk -and ($ufr.ok -eq $true) -and ($ufr.steps_done -eq $ufr.steps_total) -and $fillresizeOk; Note-Sheets 'install_test.ps1:1452 $sheetsOk = $sheetsOk -and ($ufr.ok -eq $true) -and ($ufr.steps_done -eq $ufr.steps_total) -and $fillresizeOk'
# RUNBOOK §4g gap 8b slice 3b: a ROTATED free fill (90°) resized by its turned corner handle – saved corners
# (475,925) / (775,1075) mil as i32 (1e-4 mil) within 0.1 mm
$sampleFrr = Join-Path $Out "sample_fillresizerot"
$ufrrF = Join-Path $Out "ui_script_fillresizerot.json"
$ufrr = Read-Json $ufrrF
$frrBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleFrr "Demo.PcbDoc"))
$frrWant = @(4750000, 9250000, 7750000, 10750000)
$frrHits = 0
for ($i = 0; $i -le $frrBytes.Length - 16; $i++) {
  $okc = $true
  for ($j = 0; $j -lt 4; $j++) { if ([Math]::Abs([BitConverter]::ToInt32($frrBytes, $i + 4 * $j) - $frrWant[$j]) -gt 39370) { $okc = $false; break } }
  if ($okc) { $frrHits++ }
}
$fillresizerotOk = ($frrHits -eq 1)
$sheetsOk = $sheetsOk -and ($ufrr.ok -eq $true) -and ($ufrr.steps_done -eq $ufrr.steps_total) -and $fillresizerotOk; Note-Sheets 'install_test.ps1:1467 $sheetsOk = $sheetsOk -and ($ufrr.ok -eq $true) -and ($ufrr.steps_done -eq $ufrr.steps_total) -and $fillresize'
# RUNBOOK §4g gap 8d slice 1: the sample's GND polygon pour deleted (Delete, Ctrl+Z, Edit › Delete) and saved – no
# polygon record left in the file (NAME=GND_BOTTOM / POLYGONTYPE=Polygon gone)
$samplePd = Join-Path $Out "sample_polydel"
$updF = Join-Path $Out "ui_script_polydel.json"
$upd = Read-Json $updF
$pdText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePd "Demo.PcbDoc")))
$polydelOk = ($pdText.Length -gt 0) -and (-not $pdText.Contains("GND_BOTTOM")) -and (-not $pdText.Contains("POLYGONTYPE=Polygon"))
$sheetsOk = $sheetsOk -and ($upd.ok -eq $true) -and ($upd.steps_done -eq $upd.steps_total) -and $polydelOk; Note-Sheets 'install_test.ps1:1475 $sheetsOk = $sheetsOk -and ($upd.ok -eq $true) -and ($upd.steps_done -eq $upd.steps_total) -and $polydelOk'
# RUNBOOK §4g gap 15: Ctrl+R rubber stamp – two copies of the free track placed by clicks 5 / 10 mm above, Esc, saved
$sampleSp = Join-Path $Out "sample_stamp"
$uspF = Join-Path $Out "ui_script_stamp.json"
$usp2 = Read-Json $uspF
$spBytes = [System.IO.File]::ReadAllBytes((Join-Path $sampleSp "Demo.PcbDoc"))
$spYs = New-Object System.Collections.Generic.HashSet[string]
for ($i = 0; $i -le $spBytes.Length - 16; $i++) {
  $x1 = [BitConverter]::ToInt32($spBytes, $i); $y1 = [BitConverter]::ToInt32($spBytes, $i + 4)
  $x2 = [BitConverter]::ToInt32($spBytes, $i + 8); $y2 = [BitConverter]::ToInt32($spBytes, $i + 12)
  if (($x2 - $x1 -eq 3700000) -and ($y1 -eq $y2) -and ($y1 -gt 0) -and ($y1 -lt 200000000)) { [void]$spYs.Add("$x1,$y1") }
}
$spY = @($spYs | ForEach-Object { [math]::Round([int]($_ -split ",")[1] / 10000) } | Sort-Object)
$stampOk = ($spY.Count -eq 3) -and ($spY[0] -eq 600) -and ([math]::Abs($spY[1] - 797) -le 4) -and ([math]::Abs($spY[2] - 994) -le 4)
$sheetsOk = $sheetsOk -and ($usp2.ok -eq $true) -and ($usp2.steps_done -eq $usp2.steps_total) -and $stampOk; Note-Sheets 'install_test.ps1:1489 $sheetsOk = $sheetsOk -and ($usp2.ok -eq $true) -and ($usp2.steps_done -eq $usp2.steps_total) -and $stampOk'
# RUNBOOK §4g gap 7b: R1 copied and pasted twice (Ctrl+C / Ctrl+V, Edit › Copy / Paste) and saved – the file holds
# R1, R2, R3 (three R0603 records) and MH1
$sampleCc = Join-Path $Out "sample_compclip"
$uccF = Join-Path $Out "ui_script_compclip.json"
$ucc = Read-Json $uccF
$ccText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleCc "Demo.PcbDoc")))
$compclipOk = $ccText.Contains("SOURCEDESIGNATOR=R1|") -and $ccText.Contains("SOURCEDESIGNATOR=R2|") -and $ccText.Contains("SOURCEDESIGNATOR=R3|") -and $ccText.Contains("SOURCEDESIGNATOR=MH1|") -and (([regex]::Matches($ccText, "PATTERN=R0603")).Count -eq 3)
$sheetsOk = $sheetsOk -and ($ucc.ok -eq $true) -and ($ucc.steps_done -eq $ucc.steps_total) -and $compclipOk; Note-Sheets 'install_test.ps1:1497 $sheetsOk = $sheetsOk -and ($ucc.ok -eq $true) -and ($ucc.steps_done -eq $ucc.steps_total) -and $compclipOk'
# QUEUE Q-022: Ctrl+V floats until a click (Esc dropped the first one), Paste Special with Duplicate designator, Alt+Insert
# on Bottom Layer, Ctrl+R stamped two components - the file holds five R0603 records, R1 twice, R2, R3 and R4
$ups22 = Read-Json (Join-Path $Out "ui_script_pastespec.json")
$ps22Text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pastespec") "Demo.PcbDoc")))
$pastespecOk = (([regex]::Matches($ps22Text, "PATTERN=R0603")).Count -eq 5) -and (([regex]::Matches($ps22Text, "SOURCEDESIGNATOR=R1\|")).Count -eq 2) -and $ps22Text.Contains("SOURCEDESIGNATOR=R2|") -and $ps22Text.Contains("SOURCEDESIGNATOR=R3|") -and $ps22Text.Contains("SOURCEDESIGNATOR=R4|")
$sheetsOk = $sheetsOk -and ($ups22.ok -eq $true) -and ($ups22.steps_done -eq $ups22.steps_total) -and $pastespecOk; Note-Sheets 'install_test.ps1:1503 $sheetsOk = $sheetsOk -and ($ups22.ok -eq $true) -and ($ups22.steps_done -eq $ups22.steps_total) -and $pastesp'
Write-Host "Q-022 pastespec $pastespecOk"
# QUEUE Q-506: Paste Array - three copies of R1 in a line and four in a circle are in the saved board, each one once
$upa506 = Read-Json (Join-Path $Out "ui_script_pastearray.json")
$pa506Text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pastearray") "Demo.PcbDoc")))
$pastearrayOk = ([regex]::Matches($pa506Text, "PATTERN=R0603")).Count -eq 8
foreach ($n in 1..8) { $pastearrayOk = $pastearrayOk -and (([regex]::Matches($pa506Text, "SOURCEDESIGNATOR=R$n\|")).Count -eq 1) }
$sheetsOk = $sheetsOk -and ($upa506.ok -eq $true) -and ($upa506.steps_done -eq $upa506.steps_total) -and $pastearrayOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and pastearray'
Write-Host "Q-506 pastearray $pastearrayOk"
# QUEUE Q-059: Paste Special › Add to component class put R1's copy R2 into the sample's class Passives (members
# M0=R1, M1=R2); the track with net SIG pasted into a new board with Keep net name created the net SIG there
$upc = Read-Json (Join-Path $Out "ui_script_pasteclass.json")
$pcText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pasteclass") "Demo.PcbDoc")))
$pcnPath = Join-Path (Join-Path $Out "sample_pasteclass") "PCB1.PcbDoc"
$pcnText = if (Test-Path $pcnPath) { [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($pcnPath)) } else { "" }
$pasteclassOk = $pcText.Contains("SOURCEDESIGNATOR=R2|") -and $pcText.Contains("|NAME=Passives|") -and $pcText.Contains("|M0=R1|M1=R2|") -and $pcnText.Contains("|NAME=SIG|")
$sheetsOk = $sheetsOk -and ($upc.ok -eq $true) -and ($upc.steps_done -eq $upc.steps_total) -and $pasteclassOk; Note-Sheets 'install_test.ps1:1512 $sheetsOk = $sheetsOk -and ($upc.ok -eq $true) -and ($upc.steps_done -eq $upc.steps_total) -and $pasteclassOk'
Write-Host "Q-059 pasteclass $pasteclassOk"
# QUEUE Q-041 (rules + DRC): the Rules editor saved its new rule (record Width_1: priority 2 of 3 Width rules, the
# custom query, the typed maximum) as an 8th record; the Design Rule Checker saved the Online list without Width
# (ordinal 2; the Batch list keeps it) and wrote the report page that names every rule of the board; a DRC row and an
# ERC row jump to their place; the online check lists and marks a violation made by a drag and forgets it on undo
$uq41r = Read-Json (Join-Path $Out "ui_script_rulesedit.json")
$q41rText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_rulesedit") "Demo.PcbDoc")))
$ruleseditOk = $q41rText.Contains("|NAME=Width_1|ENABLED=TRUE|PRIORITY=2|") -and $q41rText.Contains("MAXLIMIT=19.685mil") -and $q41rText.Contains("SCOPE1EXPRESSION=InNet('SIG') Or InNet('GND')|") -and (([regex]::Matches($q41rText, "\|UNIQUEID=")).Count -eq 8)
$uq41d = Read-Json (Join-Path $Out "ui_script_drcdialog.json")
# CI fix (desktop / rust RED since 929c91db): read ONE stream of a compound file (storage/stream path) - a record that crosses a sector
# boundary is not contiguous in the raw file bytes
function Get-CfbStream([string]$Path, [string]$Want) {
    $b = [System.IO.File]::ReadAllBytes($Path)
    $end = [uint32]4294967290
    $ss = 1 -shl [System.BitConverter]::ToUInt16($b, 30)
    $mss = 1 -shl [System.BitConverter]::ToUInt16($b, 32)
    $difat = New-Object 'System.Collections.Generic.List[uint32]'
    for ($i = 0; $i -lt 109; $i++) { $difat.Add([System.BitConverter]::ToUInt32($b, 76 + 4 * $i)) }
    $nxt = [System.BitConverter]::ToUInt32($b, 68)
    $left = [System.BitConverter]::ToUInt32($b, 72)
    while ($left -gt 0 -and $nxt -lt $end) {
        $o = [int64]$ss * ([int64]$nxt + 1)
        for ($i = 0; $i -lt $ss - 4; $i += 4) { $difat.Add([System.BitConverter]::ToUInt32($b, $o + $i)) }
        $nxt = [System.BitConverter]::ToUInt32($b, $o + $ss - 4)
        $left--
    }
    $fat = New-Object 'System.Collections.Generic.List[uint32]'
    $nfat = [System.BitConverter]::ToUInt32($b, 44)
    for ($k = 0; $k -lt $nfat; $k++) {
        $o = [int64]$ss * ([int64]$difat[$k] + 1)
        for ($i = 0; $i -lt $ss; $i += 4) { $fat.Add([System.BitConverter]::ToUInt32($b, $o + $i)) }
    }
    function Get-Chain([uint32]$Start, $Table) {
        $out = New-Object 'System.Collections.Generic.List[uint32]'
        $s = $Start
        while ($s -lt $end -and $out.Count -le $Table.Count) { $out.Add($s); $s = $Table[[int]$s] }
        return ,$out
    }
    function Get-Sectors($Chain) {
        $ms = New-Object System.IO.MemoryStream
        foreach ($s in $Chain) { $ms.Write($b, [int]([int64]$ss * ([int64]$s + 1)), $ss) }
        return ,$ms.ToArray()
    }
    $dirb = Get-Sectors (Get-Chain ([System.BitConverter]::ToUInt32($b, 48)) $fat)
    $ents = @()
    for ($i = 0; $i + 128 -le $dirb.Length; $i += 128) {
        $n = [System.BitConverter]::ToUInt16($dirb, $i + 64)
        $ents += ,@(
            [System.Text.Encoding]::Unicode.GetString($dirb, $i, [Math]::Max($n - 2, 0)),
            [System.BitConverter]::ToUInt32($dirb, $i + 68),
            [System.BitConverter]::ToUInt32($dirb, $i + 72),
            [System.BitConverter]::ToUInt32($dirb, $i + 76),
            [System.BitConverter]::ToUInt32($dirb, $i + 116),
            [System.BitConverter]::ToUInt32($dirb, $i + 120))
    }
    $cur = 0
    foreach ($part in $Want.Split("/")) {
        $found = -1
        $todo = New-Object 'System.Collections.Generic.Stack[uint32]'
        $todo.Push($ents[$cur][3])
        while ($todo.Count -gt 0) {
            $k = $todo.Pop()
            if ($k -lt $ents.Count) {
                if ($ents[$k][0] -ieq $part) { $found = [int]$k; break }
                $todo.Push($ents[$k][1]); $todo.Push($ents[$k][2])
            }
        }
        if ($found -lt 0) { return ,[byte[]]@() }
        $cur = $found
    }
    $start = $ents[$cur][4]
    $size = [int]$ents[$cur][5]
    if ($size -lt [System.BitConverter]::ToUInt32($b, 56)) {
        $root = Get-Sectors (Get-Chain $ents[0][4] $fat)
        $mfat = New-Object 'System.Collections.Generic.List[uint32]'
        $mfb = Get-Sectors (Get-Chain ([System.BitConverter]::ToUInt32($b, 60)) $fat)
        for ($i = 0; $i -lt $mfb.Length; $i += 4) { $mfat.Add([System.BitConverter]::ToUInt32($mfb, $i)) }
        $ms = New-Object System.IO.MemoryStream
        foreach ($m in (Get-Chain $start $mfat)) { $ms.Write($root, [int]$m * $mss, $mss) }
        $data = $ms.ToArray()
    } else {
        $data = Get-Sectors (Get-Chain $start $fat)
    }
    return ,[byte[]]($data[0..([Math]::Max($size, 1) - 1)])
}
# QUEUE Q-121 part 2 pourhatch: the hatched pour saved in the form measured in RefEDA (N-051) - its Polygons6 record (the
# second) with HATCHSTYLE=Vertical, GRIDSIZE=20mil, TRACKWIDTH=8mil; its copper = Tracks6 records with polygon index 1
# (at least 8; head flags 0x000C hatch / 0x000E border, both present, no other); no Regions6 record of polygon 1
$uphh = Read-Json (Join-Path $Out "ui_script_pourhatch.json")
$phFile = Join-Path (Join-Path $Out "sample_pourhatch") "Demo.PcbDoc"
function Get-PourHeads([byte[]]$d) {
  $out = @(); $i = 0
  while ($i + 12 -le $d.Length) {
    $n = [System.BitConverter]::ToUInt32($d, $i + 1)
    if ([System.BitConverter]::ToUInt16($d, $i + 10) -eq 1) { $out += [int][System.BitConverter]::ToUInt16($d, $i + 6) }
    $i += 5 + [int]$n
  }
  return ,$out
}
$pourhatchOk = $false
if (Test-Path $phFile) {
  $phPolyText = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $phFile "Polygons6/Data"))
  $phPolys = @([regex]::Matches($phPolyText, "POLYGONTYPE=Polygon[^\x00]*") | ForEach-Object { $_.Value + "|" })
  $phTracks = Get-PourHeads (Get-CfbStream $phFile "Tracks6/Data")
  $phRegions = Get-PourHeads (Get-CfbStream $phFile "Regions6/Data")
  $phKinds = (@($phTracks | Sort-Object -Unique) -join ",")
  $pourhatchOk = ($phPolys.Count -eq 2) -and $phPolys[1].Contains("|HATCHSTYLE=Vertical|") -and $phPolys[1].Contains("|GRIDSIZE=20mil|") -and $phPolys[1].Contains("|TRACKWIDTH=8mil|") -and ($phTracks.Count -ge 8) -and ($phKinds -eq "12,14") -and ($phRegions.Count -eq 0)
}
$sheetsOk = $sheetsOk -and ($uphh.ok -eq $true) -and ($uphh.steps_done -eq $uphh.steps_total) -and $pourhatchOk; Note-Sheets 'install_test.ps1 Q-121 pourhatchOk'
# QUEUE Q-507 fanout: the connection of R1 (a track and a via) is gone, two stubs with a via each are saved
$ufo = Read-Json (Join-Path $Out "ui_script_fanout.json")
$foFile = Join-Path (Join-Path $Out "sample_fanout") "Demo.PcbDoc"
$foSaved = @()
if (Test-Path $foFile) { $foSaved = @("Tracks6/Header", "Vias6/Header" | ForEach-Object { [BitConverter]::ToUInt32((Get-CfbStream $foFile $_), 0) }) }
$sheetsOk = $sheetsOk -and ($ufo.ok -eq $true) -and ($ufo.steps_done -eq $ufo.steps_total) -and (($foSaved -join ",") -eq "2,2"); Note-Sheets "install_test.ps1 Q-507 fanout: saved tracks and vias $($foSaved -join ',')"
# Q-374 fillextras: exactly three saved fills (Fills6 bodies: layer u8 0 - 1 top / 32 bottom, net u16 3 - index in Nets6,
# 0xffff none, corners 4 x i32 13..29 in 1e-4 mil, within 0.1 mm): the one over R1 pad 1 took its net GND, the one after L
# is on the bottom layer, the Alt one keeps the second corner at y 850 (the click was at 860); the last two have no net
$ufx = Read-Json (Join-Path $Out "ui_script_fillextras.json")
$fxFile = Join-Path (Join-Path $Out "sample_fillextras") "Demo.PcbDoc"
$fxCount = 0; $fxHits = @(0, 0, 0); $fxGnd = $false
if (Test-Path $fxFile) {
  $fxGnd = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream $fxFile "Nets6/Data")) -cmatch "^[^A-Za-z]*\|NAME=GND[\|\x00]"
  $fxWant = @(@(1, 0, 540, 570, 595, 630), @(32, 65535, 800, 800, 1000, 1000), @(1, 65535, 1100, 800, 1250, 850))
  $fxs = Get-CfbStream $fxFile "Fills6/Data"
  $i = 0
  while ($i + 5 + 29 -le $fxs.Length) {
    $fxCount++
    for ($k = 0; $k -lt 3; $k++) {
      $w = $fxWant[$k]; $near = ($fxs[$i + 5] -eq $w[0]) -and ([BitConverter]::ToUInt16($fxs, $i + 8) -eq $w[1])
      for ($j = 0; $j -lt 4; $j++) { if ([math]::Abs([long][BitConverter]::ToInt32($fxs, $i + 18 + 4 * $j) - [long]$w[2 + $j] * 10000) -gt 39370) { $near = $false } }
      if ($near) { $fxHits[$k]++ }
    }
    $i += 5 + [int][BitConverter]::ToUInt32($fxs, $i + 1)
  }
}
$fillextrasOk = $fxGnd -and ($fxCount -eq 3) -and (($fxHits -join ",") -eq "1,1,1")
$sheetsOk = $sheetsOk -and ($ufx.ok -eq $true) -and ($ufx.steps_done -eq $ufx.steps_total) -and $fillextrasOk; Note-Sheets "install_test.ps1 Q-374 fillextrasOk (GND $fxGnd, $fxCount fills, hits $($fxHits -join ','))"
# QUEUE Q-490 stitch: the via of the sample board and the 8 stitching vias are saved
$ust = Read-Json (Join-Path $Out "ui_script_stitch.json")
$stFile = Join-Path (Join-Path $Out "sample_stitch") "Demo.PcbDoc"
$stSaved = 0
if (Test-Path $stFile) { $stSaved = [BitConverter]::ToUInt32((Get-CfbStream $stFile "Vias6/Header"), 0) }
$stitchOk = ($ust.ok -eq $true) -and ($ust.steps_done -eq $ust.steps_total) -and ($stSaved -eq 9)
Write-Host "Q-490 stitch $($ust.ok) $($ust.steps_done)/$($ust.steps_total) saved vias $stSaved"
$sheetsOk = $sheetsOk -and $stitchOk; Note-Sheets 'stitch: the ui-script or the number of saved vias'
$q41dText = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_drcdialog") "Demo.PcbDoc") "Design Rule Checker Options6/Data"))
$q41hPath = Join-Path (Join-Path (Join-Path $Out "sample_drcdialog") "Project Outputs for Demo") "Design Rule Check - Demo.html"
$q41hText = if (Test-Path $q41hPath) { [System.IO.File]::ReadAllText($q41hPath) } else { "" }
$drcdialogOk = $q41dText.Contains("ONLINERULESETTOCHECK=0,1,3,4,5,") -and $q41dText.Contains("|RULESETTOCHECK=0,1,2,3,4,5,")
foreach ($q41n in @("Clearance", "Width_GND", "RoutingVias", "HoleSize", "ShortCircuit", "UnRoutedNet")) { $drcdialogOk = $drcdialogOk -and $q41hText.Contains($q41n) }
$uq41j = Read-Json (Join-Path $Out "ui_script_drcjump.json")
$uq41e = Read-Json (Join-Path $Out "ui_script_ercjump.json")
$uq41o = Read-Json (Join-Path $Out "ui_script_drconline.json")
# drcbatch: the report page of the violations board names every rule of the checked types, the two report options
# and says how the starved thermals were counted
$uq41b = Read-Json (Join-Path $Out "ui_script_drcbatch.json")
$q41bPath = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_drcbatch") "Violations") "Project Outputs for Violations") "Design Rule Check - Violations.html"
$q41bText = if (Test-Path $q41bPath) { [System.IO.File]::ReadAllText($q41bPath) } else { "" }
$drcbatchOk = $true
foreach ($q41n in @("Clearance", "Width", "RoutingLayers", "RoutingVias", "ShortCircuit", "UnRoutedNet", "MinimumAnnularRing", "HoleSize", "UnConnectedPin", "Height", "HoleToHoleClearance", "UnpouredPolygon", "BoardOutlineClearance", "Starved thermal: 1 of 4 spokes", "Polygon neck: copper 0.102 mm", "starved thermals on (below 50 % of the spokes")) { $drcbatchOk = $drcbatchOk -and $q41bText.Contains($q41n) }
$q041Ok = $ruleseditOk -and $drcdialogOk -and $drcbatchOk
foreach ($q41u in @($uq41r, $uq41d, $uq41j, $uq41e, $uq41o, $uq41b)) { $q041Ok = $q041Ok -and ($q41u.ok -eq $true) -and ($q41u.steps_done -eq $q41u.steps_total) }
$sheetsOk = $sheetsOk -and $q041Ok; Note-Sheets 'install_test.ps1:1615 $sheetsOk = $sheetsOk -and $q041Ok'
Write-Host "Q-041 rulesedit $ruleseditOk drcdialog $drcdialogOk drcjump $($uq41j.ok) ercjump $($uq41e.ok) drconline $($uq41o.ok) drcbatch $($uq41b.ok) $drcbatchOk"
# QUEUE Q-099 (M1 step 12, after the stream reader above: PCB1.PcbDoc of M1 is large enough for a record to cross a
# sector boundary): ONE polygon pour, on the bottom layer, named after GND by Auto Naming, on a net, with the corners
# of the script and with its copper (one fill region in both region streams)
$m1PourOk = $false
if (Test-Path $m1PcbF) {
  $m1Pp = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $m1PcbF "Polygons6/Data"))
  $m1PpN = ([regex]::Matches($m1Pp, [regex]::Escape("POLYGONTYPE=Polygon"))).Count
  $m1PpR = ([regex]::Matches([System.Text.Encoding]::ASCII.GetString((Get-CfbStream $m1PcbF "Regions6/Data")), [regex]::Escape("SUBPOLYINDEX=0"))).Count
  $m1PpS = ([regex]::Matches([System.Text.Encoding]::ASCII.GetString((Get-CfbStream $m1PcbF "ShapeBasedRegions6/Data")), [regex]::Escape("SUBPOLYINDEX=0"))).Count
  $m1PourOk = ($m1PpN -eq 1) -and $m1Pp.Contains("|LAYER=BOTTOM|") -and $m1Pp.Contains("|NAME=GND_L02_P000|") -and $m1Pp.Contains("|AUTONAME=TRUE") -and ($m1Pp -match "\|NET=\d+\|") -and $m1Pp.Contains("|VX0=1771.6535mil|VY0=1771.6535mil|") -and $m1Pp.Contains("|VX2=3346.4567mil|VY2=2952.7559mil|") -and $m1Pp.Contains("|HATCHSTYLE=Solid|") -and ($m1PpR -eq 1) -and ($m1PpS -eq 1)
}
$sheetsOk = $sheetsOk -and $m1PourOk; Note-Sheets 'install_test.ps1 Q-099 m1PourOk'
Write-Host "Q-099 m1 step 12 pour $m1PourOk"
# QUEUE Q-114 (M1 steps 9 + 13, through the stream reader): the board of Add New has six rules - Clearance 0.2 mm and Width
# 0.2 / 0.25 / 1 mm as step 9 typed them; the Design Rule Checker options are saved with Batch Un-Routed Net (16)
# ticked (Q-096: step 11 routes every net) and the Online list of a new board (measured, Q-276); the 20 parts stand inside the 50 x 40 mm
# shape (reference points); Q-096 (M1 step 11): Tracks6 = the 20 silk lines of the footprints + the routed copper (22
# routes of at least two tracks + the bottom track; the track made on purpose is gone), Vias6 = the one GND via
$m1RulesOk = $false
if (Test-Path $m1PcbF) {
  $m1L1 = [System.Text.Encoding]::GetEncoding(28591)
  $m1Inv = [System.Globalization.CultureInfo]::InvariantCulture
  $m1Rl = $m1L1.GetString((Get-CfbStream $m1PcbF "Rules6/Data"))
  $m1Do = $m1L1.GetString((Get-CfbStream $m1PcbF "Design Rule Checker Options6/Data"))
  $m1RlN = ([regex]::Matches($m1Rl, [regex]::Escape("|RULEKIND="))).Count
  $m1RlHb = Get-CfbStream $m1PcbF "Rules6/Header"; $m1TrHb = Get-CfbStream $m1PcbF "Tracks6/Header"; $m1ViHb = Get-CfbStream $m1PcbF "Vias6/Header"
  $m1ViH = -1; if ($m1ViHb.Length -ge 4) { $m1ViH = [System.BitConverter]::ToUInt32($m1ViHb, 0) }
  $m1RlH = -1; if ($m1RlHb.Length -ge 4) { $m1RlH = [System.BitConverter]::ToUInt32($m1RlHb, 0) }
  $m1TrH = -1; if ($m1TrHb.Length -ge 4) { $m1TrH = [System.BitConverter]::ToUInt32($m1TrHb, 0) }
  $m1Bl = @()
  $m1BlM = [regex]::Match($m1Do, "\|RULESETTOCHECK=([0-9,]*)\|")
  if ($m1BlM.Success) { $m1Bl = $m1BlM.Groups[1].Value.Split(",") }
  $m1Cx = [regex]::Matches($m1L1.GetString((Get-CfbStream $m1PcbF "Components6/Data")), "\|X=([0-9.]+)mil\|Y=([0-9.]+)mil\|")
  $m1CxOk = ($m1Cx.Count -eq 20)
  foreach ($m1C in $m1Cx) {
    $m1X = [double]::Parse($m1C.Groups[1].Value, $m1Inv); $m1Y = [double]::Parse($m1C.Groups[2].Value, $m1Inv)
    $m1CxOk = $m1CxOk -and ($m1X -gt 1574.8) -and ($m1X -lt 3543.3) -and ($m1Y -gt 1574.8) -and ($m1Y -lt 3149.6)
  }
  $m1RulesOk = ($m1RlN -eq 6) -and ($m1RlH -eq 6) -and $m1Rl.Contains("|RULEKIND=Clearance|") -and $m1Rl.Contains("|GAP=7.874mil|GENERICCLEARANCE=7.874mil|") -and $m1Rl.Contains("|RULEKIND=Width|") -and $m1Rl.Contains("|MAXLIMIT=39.3701mil|MINLIMIT=7.874mil|PREFEREDWIDTH=9.8425mil") -and ($m1Bl -contains "16") -and ($m1Bl -contains "15") -and ($m1Bl -contains "18") -and ($m1Bl -contains "2") -and $m1Do.Contains("|ONLINERULESETTOCHECK=0,1,2,3,4,5,9,11,15,17,18,22,23,24,45,46,47,50,51,55,60,62,67,68|") -and $m1CxOk -and ($m1TrH -ge 65) -and ($m1TrH -le 200) -and ($m1ViH -eq 1)
}
$sheetsOk = $sheetsOk -and $m1RulesOk; Note-Sheets 'install_test.ps1 Q-114 m1RulesOk'
Write-Host "Q-114 m1 steps 9 + 13 rules / checker options / parts on the board $m1RulesOk"
# QUEUE Q-096 phase 7 (M1 step 14): the outputs of the routed M1 board in "Project Outputs for M1" - Gerber: the top
# copper names the net VCC (routed on top only), the bottom copper the net GND (pour + the track behind the via), the
# plated drill file has the via (0.7112 mm tool) and the free pads; the pick and place file lists R1 ... R20 (header + 20
# lines); the BOM one line of 20 x R0603; the Smart PDF at least two pages (sheet + board)
$m1Out = Join-Path $m1Dir "Project Outputs for M1"
function Read-M1Out([string]$rel) {
  $f = Join-Path $m1Out $rel
  if (Test-Path -LiteralPath $f) { return [System.IO.File]::ReadAllText($f, [System.Text.Encoding]::UTF8) }
  return ""
}
$m1G1 = Read-M1Out "Gerber\copper_l1.gbr"; $m1G2 = Read-M1Out "Gerber\copper_l2.gbr"; $m1Drl = Read-M1Out "Gerber\drill_pth.drl"
$m1OutG1 = $m1G1.Contains("%TF.FileFunction,Copper,L1,Top") -and $m1G1.Contains("%TO.N,VCC*%")
$m1OutG2 = $m1G2.Contains("%TF.FileFunction,Copper,L2,Bot") -and $m1G2.Contains("%TO.N,GND*%") -and (-not $m1G2.Contains("%TO.N,VCC*%"))
$m1OutDrl = $m1Drl.Contains("T1C0.711200") -and $m1Drl.Contains("X51.000000Y51.000000") -and $m1Drl.Contains("X63.500000Y51.000000") -and (([regex]::Matches($m1Drl, "(?m)^X[0-9.]+Y[0-9.]+\r?$")).Count -eq 3)
$m1PpL = @((Read-M1Out "Pick Place\Pick Place for PCB1.csv") -split "\r?\n" | Where-Object { $_ -ne "" } | ForEach-Object { ($_ -split ",")[0] })
$m1PpWant = @(1..20 | ForEach-Object { "R$_" } | Sort-Object)
$m1OutPp = ($m1PpL.Count -eq 21) -and ($m1PpL[0] -eq "Designator") -and ((@($m1PpL[1..20] | Sort-Object) -join ",") -eq ($m1PpWant -join ","))
$m1OutBom = $false
foreach ($m1BomL in ((Read-M1Out "BOM\PCB1 BOM.csv") -split "\r?\n")) {
  if ($m1BomL.StartsWith("1,20,") -and $m1BomL.Contains(",R0603,") -and $m1BomL.Contains("R1, R2, ") -and $m1BomL.Contains("R20")) { $m1OutBom = $true }
}
# the BOM of the Reports menu is for a spreadsheet: it starts with the UTF-8 mark, the pick and place file does not
function Test-M1Mark([string]$rel) {
  $f = Join-Path $m1Out $rel
  if (-not (Test-Path -LiteralPath $f)) { return $false }
  $b = [System.IO.File]::ReadAllBytes($f)
  return ($b.Length -ge 3) -and ($b[0] -eq 0xEF) -and ($b[1] -eq 0xBB) -and ($b[2] -eq 0xBF)
}
$m1OutBom = $m1OutBom -and (Test-M1Mark "BOM\PCB1 BOM.csv")
$m1OutPp = $m1OutPp -and (-not (Test-M1Mark "Pick Place\Pick Place for PCB1.csv"))
$m1OutPdf = $false
$m1PdfF = Join-Path $m1Out "PDF\M1.pdf"
if (Test-Path -LiteralPath $m1PdfF) {
  $m1PdfT = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($m1PdfF))
  $m1OutPdf = $m1PdfT.StartsWith("%PDF-") -and (([regex]::Matches($m1PdfT, "/Type\s*/Page\b")).Count -ge 2)
}
$m1OutputsOk = $m1OutG1 -and $m1OutG2 -and $m1OutDrl -and $m1OutPp -and $m1OutBom -and $m1OutPdf
$sheetsOk = $sheetsOk -and $m1OutputsOk; Note-Sheets 'install_test.ps1 Q-096 m1OutputsOk'
Write-Host "Q-096 m1 steps 11 + 14 routed board / outputs $m1OutG1 $m1OutG2 $m1OutDrl $m1OutPp $m1OutBom $m1OutPdf"
# QUEUE Q-074: drccopper - Report Dead Copper ticked in the window: the report page lists the island of GND_BOTTOM
# and says which area was used
$uq74 = Read-Json (Join-Path $Out "ui_script_drccopper.json")
$q74Path = Join-Path (Join-Path (Join-Path $Out "sample_drccopper") "Project Outputs for Demo") "Design Rule Check - Demo.html"
$q74Text = if (Test-Path $q74Path) { [System.IO.File]::ReadAllText($q74Path) } else { "" }
$drccopperOk = $true
foreach ($q74n in @("Dead copper: an island of Polygon GND_BOTTOM", "broken planes on", "dead copper on (islands from 100 sq mil")) { $drccopperOk = $drccopperOk -and $q74Text.Contains($q74n) }
$q074Ok = $drccopperOk -and ($uq74.ok -eq $true) -and ($uq74.steps_done -eq $uq74.steps_total)
$sheetsOk = $sheetsOk -and $q074Ok; Note-Sheets 'install_test.ps1:1638 $sheetsOk = $sheetsOk -and $q074Ok'
Write-Host "Q-074 drccopper $($uq74.ok) $($uq74.steps_done) / $($uq74.steps_total) $drccopperOk"
# QUEUE Q-052: drcmore - the nine checks of Q-052 on MoreViolations.PcbDoc (online rows follow a dragged part, the
# batch check lists one violation per type, each row selects its culprits); the report page names the nine rules
$uq52 = Read-Json (Join-Path $Out "ui_script_drcmore.json")
$q52Path = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_drcmore") "MoreViolations") "Project Outputs for MoreViolations") "Design Rule Check - MoreViolations.html"
$q52Text = if (Test-Path $q52Path) { [System.IO.File]::ReadAllText($q52Path) } else { "" }
$drcmoreOk = $true
foreach ($q52n in @("SMDToCorner", "ComponentClearance", "SMDToPlane", "DiffPairsRouting", "MinimumSolderMaskSliver", "SilkToSolderMaskClearance", "SilkToSilkClearance", "NetAntennae", "SMDEntry", "stub 3.810 mm", "through a long side of the pad")) { $drcmoreOk = $drcmoreOk -and $q52Text.Contains($q52n) }
$q052Ok = $drcmoreOk -and ($uq52.ok -eq $true) -and ($uq52.steps_done -eq $uq52.steps_total)
$sheetsOk = $sheetsOk -and $q052Ok; Note-Sheets 'install_test.ps1:1648 $sheetsOk = $sheetsOk -and $q052Ok'
Write-Host "Q-052 drcmore $($uq52.ok) $($uq52.steps_done) / $($uq52.steps_total) $drcmoreOk"
# QUEUE Q-518 deletepad: 6 of the 7 pads are saved, each with its GUID (the via has one, too) and its unique id
$udp = Read-Json (Join-Path $Out "ui_script_deletepad.json")
$dpFile = Join-Path (Join-Path (Join-Path $Out "sample_deletepad") "PadLists") "PadLists.PcbDoc"
$dpSaved = ""
if (Test-Path $dpFile) { $dpSaved = (@("Pads6", "PrimitiveGuids", "UniqueIDPrimitiveInformation") | ForEach-Object { [BitConverter]::ToUInt32((Get-CfbStream $dpFile "$_/Header"), 0) }) -join "," }
$deletepadOk = ($udp.ok -eq $true) -and ($udp.steps_done -eq $udp.steps_total) -and ($dpSaved -eq "6,7,6")
Write-Host "Q-518 deletepad $($udp.ok) $($udp.steps_done)/$($udp.steps_total) saved pads, guids, ids $dpSaved"
$sheetsOk = $sheetsOk -and $deletepadOk; Note-Sheets 'deletepad: the ui-script or the number of saved pads and entries'
# deletepart: R1 goes with its two pads, 1 of 2 components and 5 of 7 pads are saved
$udt = Read-Json (Join-Path $Out "ui_script_deletepart.json")
$dtFile = Join-Path (Join-Path (Join-Path $Out "sample_deletepart") "PadLists") "PadLists.PcbDoc"
$dtSaved = ""
if (Test-Path $dtFile) { $dtSaved = (@("Components6", "Pads6", "PrimitiveGuids", "UniqueIDPrimitiveInformation") | ForEach-Object { [BitConverter]::ToUInt32((Get-CfbStream $dtFile "$_/Header"), 0) }) -join "," }
$deletepartOk = ($udt.ok -eq $true) -and ($udt.steps_done -eq $udt.steps_total) -and ($dtSaved -eq "1,5,6,5")
Write-Host "deletepart $($udt.ok) $($udt.steps_done)/$($udt.steps_total) saved components, pads, guids, ids $dtSaved"
$sheetsOk = $sheetsOk -and $deletepartOk; Note-Sheets 'deletepart: the ui-script or the number of saved components, pads and entries'
# QUEUE Q-431: angleneck - Acute Angle and SMD Neck-Down rules made, checked by the batch check and saved
$uq431 = Read-Json (Join-Path $Out "ui_script_angleneck.json")
$q431Text = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_angleneck") "Demo.PcbDoc") "Rules6/Data"))
$q431Counts = @("RULEKIND=AcuteAngle|", "|MINIMUM= 6.00000000000000E+0001|", "RULEKIND=SMDNeckDown|", "|PERCENT=5.000") | ForEach-Object { ([regex]::Matches($q431Text, [regex]::Escape($_))).Count }
$q431Ok = (($q431Counts -join ",") -eq "1,1,1,1") -and ($uq431.ok -eq $true) -and ($uq431.steps_done -eq $uq431.steps_total)
$sheetsOk = $sheetsOk -and $q431Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q431Ok'
Write-Host "Q-431 angleneck $($uq431.ok) $($uq431.steps_done) / $($uq431.steps_total) $($q431Counts -join ',')"
# QUEUE Q-137: every text of the board saved by placestring stands at its position in RefEDA too - geometry bytes 232..240
# say "no second place" (zeros there open the text at 0, 0) and 244..252 repeat the position at 13..21
[byte[]]$q137 = Get-CfbStream (Join-Path (Join-Path $Out "sample_placestring") "Demo.PcbDoc") "Texts6/Data"
$q137I = 0; $q137N = 0; $q137Places = 0
while ($q137I + 5 -le $q137.Length) {
  $q137E = $q137I + 5 + [System.BitConverter]::ToInt32($q137, $q137I + 1)
  $q137N++
  if ($q137E - $q137I -ge 257) {
    $q137Hex = [System.BitConverter]::ToString($q137, $q137I + 5, 252).Split("-")
    if ((($q137Hex[232..239] -join "") -eq "0000008000000080") -and (($q137Hex[244..251] -join "") -eq ($q137Hex[13..20] -join ""))) { $q137Places++ }
  }
  $q137I = $q137E + 4 + [System.BitConverter]::ToInt32($q137, $q137E)
}
$q137Ok = ($q137N -ge 4) -and ($q137Places -eq $q137N)
$sheetsOk = $sheetsOk -and $q137Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q137Ok'
Write-Host "Q-137 text places $q137Places / $q137N"
# QUEUE Q-135: q135cc - Component Clearance Vertical Clearance Mode Infinite + the two key-only boxes, saved board
$uq135 = Read-Json (Join-Path $Out "ui_script_q135cc.json")
$q135P = Join-Path (Join-Path (Join-Path $Out "sample_q135cc") "MoreViolations") "MoreViolations.PcbDoc"
$q135Text = if (Test-Path $q135P) { [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($q135P)) } else { "" }
$q135Saved = $q135Text.Contains("|VERTICALGAP=100000mil|") -and $q135Text.Contains("DONOTCHECKWITHOUT3DBODY=TRUE") -and $q135Text.Contains("CHECKCOMPONENTBOUNDARY=TRUE") -and $q135Text.Contains("|COLLISIONCHECKMODE=1|")
$q135Ok = $q135Saved -and ($uq135.ok -eq $true) -and ($uq135.steps_done -eq $uq135.steps_total)
$sheetsOk = $sheetsOk -and $q135Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q135Ok'
Write-Host "Q-135 q135cc $($uq135.ok) $($uq135.steps_done) / $($uq135.steps_total) $q135Saved"
# QUEUE Q-053: pourcutout - a polygon pour cutout and a board cutout placed, moved, reshaped, re-kinded and deleted in
# the installed app; the saved board holds ONE region record of kind 1 (TOP) and ONE of kind 3 (MULTILAYER), in both
# region streams (read as streams: a record may cross a sector boundary)
$uq53 = Read-Json (Join-Path $Out "ui_script_pourcutout.json")
$q53Doc = Join-Path (Join-Path $Out "sample_pourcutout") "Demo.PcbDoc"
$q53r = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream $q53Doc "Regions6/Data"))
$q53s = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream $q53Doc "ShapeBasedRegions6/Data"))
$pourcutoutSaved = @()
foreach ($q53t in @($q53r, $q53s)) { foreach ($q53n in @("|KIND=1|", "|ISBOARDCUTOUT=TRUE", "V7_LAYER=MULTILAYER|")) { $pourcutoutSaved += ([regex]::Matches($q53t, [regex]::Escape($q53n))).Count } }
$q053CutoutOk = (($pourcutoutSaved -join ",") -eq "1,1,1,1,1,1") -and ($uq53.ok -eq $true) -and ($uq53.steps_done -eq $uq53.steps_total)
$sheetsOk = $sheetsOk -and $q053CutoutOk; Note-Sheets 'install_test.ps1:1660 $sheetsOk = $sheetsOk -and $q053CutoutOk'
Write-Host "Q-053 pourcutout $($uq53.ok) $($uq53.steps_done) / $($uq53.steps_total) $($pourcutoutSaved -join ',')"
# QUEUE Q-053: convertshape - Tools > Convert > Create ... from Selected Primitives and Define Board Shape from Selected
# Objects; the saved board holds a free copper region, a polygon pour cutout and two board cutouts (closed outline +
# outer edges of the open L) in both region streams, and the board record is the 3-37 mm x 3-27 mm rectangle
$uq53c = Read-Json (Join-Path $Out "ui_script_convertshape.json")
$q53cDoc = Join-Path (Join-Path $Out "sample_convertshape") "Demo.PcbDoc"
$q53cBoard = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q53cDoc "Board6/Data"))
$convertshapeSaved = @()
foreach ($q53cs in @("Regions6/Data", "ShapeBasedRegions6/Data")) { $q53ct = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream $q53cDoc $q53cs)); foreach ($q53cn in @("|KIND=0|SUBPOLYINDEX=-1|", "|KIND=1|", "|ISBOARDCUTOUT=TRUE", "V7_LAYER=MULTILAYER|")) { $convertshapeSaved += ([regex]::Matches($q53ct, [regex]::Escape($q53cn))).Count } }
$convertshapeBoard = $q53cBoard.Contains("|VX0=118.1102mil|VY0=118.1102mil|") -and $q53cBoard.Contains("|VX2=1456.6929mil|VY2=1062.9921mil|") -and $q53cBoard.Contains("|VX4=118.1102mil|VY4=118.1102mil") -and (-not $q53cBoard.Contains("|VX5="))
$q053ConvertOk = (($convertshapeSaved -join ",") -eq "3,1,2,2,3,1,2,2") -and $convertshapeBoard -and ($uq53c.ok -eq $true) -and ($uq53c.steps_done -eq $uq53c.steps_total)
$sheetsOk = $sheetsOk -and $q053ConvertOk; Note-Sheets 'install_test.ps1:1672 $sheetsOk = $sheetsOk -and $q053ConvertOk'
Write-Host "Q-053 convertshape $($uq53c.ok) $($uq53c.steps_done) / $($uq53c.steps_total) $($convertshapeSaved -join ',') $convertshapeBoard"
# QUEUE Q-053: polyops - slice, combine, subtract, explode; the saved board holds four polygon records (bottom pour, the
# upper slice piece 6.2-17.8 x 12.127-17.8 mm, the big pour and the small one inside it), one polygon pour cutout
# (subtract) and one free copper region (the exploded combined pour) in both region streams
$uq53p = Read-Json (Join-Path $Out "ui_script_polyops.json")
$q53pDoc = Join-Path (Join-Path $Out "sample_polyops") "Demo.PcbDoc"
$q53pPolys = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q53pDoc "Polygons6/Data"))
$polyopsPolys = (([regex]::Matches($q53pPolys, "POLYGONTYPE=Polygon")).Count -eq 4) -and $q53pPolys.Contains("|VX0=244.0945mil|VY0=477.4409mil|") -and $q53pPolys.Contains("|VX2=700.7874mil|VY2=700.7874mil|") -and $q53pPolys.Contains("|VX1=1417.3228mil|VY1=472.4409mil|")
$polyopsRegions = @()
foreach ($q53ps in @("Regions6/Data", "ShapeBasedRegions6/Data")) { $q53pt = [System.Text.Encoding]::ASCII.GetString((Get-CfbStream $q53pDoc $q53ps)); foreach ($q53pn in @("|KIND=0|SUBPOLYINDEX=-1|", "|KIND=1|")) { $polyopsRegions += ([regex]::Matches($q53pt, [regex]::Escape($q53pn))).Count } }
$q053PolyopsOk = $polyopsPolys -and (($polyopsRegions -join ",") -eq "1,1,1,1") -and ($uq53p.ok -eq $true) -and ($uq53p.steps_done -eq $uq53p.steps_total)
$sheetsOk = $sheetsOk -and $q053PolyopsOk; Note-Sheets 'install_test.ps1:1684 $sheetsOk = $sheetsOk -and $q053PolyopsOk'
Write-Host "Q-053 polyops $($uq53p.ok) $($uq53p.steps_done) / $($uq53p.steps_total) $polyopsPolys $($polyopsRegions -join ',')"
# QUEUE Q-520: regionarc - an arc on a copper region with a hole: both region streams of the saved board hold the region
# on TOP with one hole (the u16 eight bytes before the text); its outline has more than 20 corners in Regions6 and one arc
# (first byte of a 37-byte corner) in ShapeBasedRegions6
$ura520 = Read-Json (Join-Path $Out "ui_script_regionarc.json")
$ra520Doc = Join-Path (Join-Path $Out "sample_regionarc") "Demo.PcbDoc"
$ra520Saved = @()
foreach ($ra520s in @("Regions6/Data", "ShapeBasedRegions6/Data")) {
  $ra520b = [byte[]](Get-CfbStream $ra520Doc $ra520s)
  $ra520t = [System.Text.Encoding]::GetEncoding(28591).GetString($ra520b)
  foreach ($ra520m in [regex]::Matches($ra520t, 'V7_LAYER=TOP\|[^\x00]*')) {
    if ($ra520b[$ra520m.Index - 8] -ne 1) { continue }
    $ra520r = $ra520m.Index + $ra520m.Length + 1
    $ra520n = [System.BitConverter]::ToUInt32($ra520b, $ra520r)
    $ra520ring = $ra520n -gt 20
    if ($ra520s -like "Shape*") {
      $ra520arcs = 0
      for ($ra520k = 0; $ra520k -lt $ra520n; $ra520k++) { if ($ra520b[$ra520r + 4 + 37 * $ra520k] -eq 1) { $ra520arcs++ } }
      $ra520ring = $ra520arcs -eq 1
    }
    $ra520Saved += ($ra520m.Value.Contains('|ISSHAPEBASED=TRUE') -and $ra520ring)
  }
}
$regionarcOk = (($ra520Saved -join ',') -eq 'True,True') -and ($ura520.ok -eq $true) -and ($ura520.steps_done -eq $ura520.steps_total)
$sheetsOk = $sheetsOk -and $regionarcOk; Note-Sheets 'install_test.ps1 Q-520 regionarcOk'
Write-Host "Q-520 regionarc $($ra520Saved -join ',') $($ura520.steps_done) / $($ura520.steps_total)"
# QUEUE Q-053: moveshape - Move Board Shape (turned 90 deg, mirrored, put down at (2, 2) mm); the saved board record is
# the 30 x 40 mm outline from (2, 2) mm and the board cutout region is there once in both region streams
$uq53m = Read-Json (Join-Path $Out "ui_script_moveshape.json")
$q53mDoc = Join-Path (Join-Path $Out "sample_moveshape") "Demo.PcbDoc"
$q53mBoard = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q53mDoc "Board6/Data"))
$moveshapeBoard = $true
foreach ($q53mn in @('\|VX0=78\.7402mil\|VY0=78\.7402mil\|', '\|VX1=78\.7402mil\|VY1=1653\.543\dmil\|', '\|VX2=1259\.842\dmil\|VY2=1653\.543\dmil\|', '\|VX3=1259\.842\dmil\|VY3=78\.7402mil\|')) { $moveshapeBoard = $moveshapeBoard -and [regex]::IsMatch($q53mBoard, $q53mn) }
$moveshapeBoard = $moveshapeBoard -and (-not $q53mBoard.Contains("|VX5="))
$moveshapeCuts = @()
foreach ($q53ms in @("Regions6/Data", "ShapeBasedRegions6/Data")) { $moveshapeCuts += ([regex]::Matches([System.Text.Encoding]::ASCII.GetString((Get-CfbStream $q53mDoc $q53ms)), [regex]::Escape("|ISBOARDCUTOUT=TRUE"))).Count }
$q053MoveshapeOk = $moveshapeBoard -and (($moveshapeCuts -join ",") -eq "1,1") -and ($uq53m.ok -eq $true) -and ($uq53m.steps_done -eq $uq53m.steps_total)
$sheetsOk = $sheetsOk -and $q053MoveshapeOk; Note-Sheets 'install_test.ps1:1697 $sheetsOk = $sheetsOk -and $q053MoveshapeOk'
Write-Host "Q-053 moveshape $($uq53m.ok) $($uq53m.steps_done) / $($uq53m.steps_total) $moveshapeBoard $($moveshapeCuts -join ',')"
# QUEUE Q-109: q109board - P, Y; Modify Board Shape (notch 10-20 x 25-30 mm); Create Primitives from Board Shape with
# Route Tool Outline; Move Board to (5, 5) mm; the saved board record has 8 corners (+ the closing one), the lower-left
# one at (5, 5) mm and the notch corner (15, 30) mm after the move
$uq109 = Read-Json (Join-Path $Out "ui_script_q109board.json")
$q109Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q109board") "Demo.PcbDoc") "Board6/Data"))
$q109Saved = $true
foreach ($q109n in @('\|VX5=196\.8504mil\|VY5=196\.8504mil\|', '\|VX2=590\.5512mil\|VY2=1181\.1024mil\|', '\|VX8=')) { $q109Saved = $q109Saved -and [regex]::IsMatch($q109Board, $q109n) }
$q109Saved = $q109Saved -and (-not $q109Board.Contains("|VX9="))
$q109Ok = $q109Saved -and ($uq109.ok -eq $true) -and ($uq109.steps_done -eq $uq109.steps_total)
$sheetsOk = $sheetsOk -and $q109Ok; Note-Sheets 'install_test.ps1:1708 $sheetsOk = $sheetsOk -and $q109Ok'
Write-Host "Q-109 q109board $($uq109.ok) $($uq109.steps_done) / $($uq109.steps_total) $q109Saved"
# QUEUE Q-110: q110guides - the saved board record holds the polar grid and ONE guide: the vertical one moved to
# x = 25 mm (984.252mil); the point guide was deleted
$uq110 = Read-Json (Join-Path $Out "ui_script_q110guides.json")
$q110Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q110guides") "Demo.PcbDoc") "Board6/Data"))
$q110Saved = $q110Board.Contains("|GR0_TYPE=PolarGrid|") -and $q110Board.Contains("|GU0_TYPE=Line|") -and $q110Board.Contains("|GU0_X1=984.252mil|GU0_Y1=-99999mil|GU0_X2=984.252mil|GU0_Y2=99999mil|") -and (-not $q110Board.Contains("|GU1_"))
$q110Ok = $q110Saved -and ($uq110.ok -eq $true) -and ($uq110.steps_done -eq $uq110.steps_total)
$sheetsOk = $sheetsOk -and $q110Ok; Note-Sheets 'install_test.ps1:1716 $sheetsOk = $sheetsOk -and $q110Ok'
Write-Host "Q-110 q110guides $($uq110.ok) $($uq110.steps_done) / $($uq110.steps_total) $q110Saved"
# QUEUE Q-128: q128guides - the saved board record holds guide 1 turned to +45 degrees at X = 15 mm (590.5512mil),
# the point guide moved to (5, 27) mm (196.8504mil, 1062.9921mil), no third guide; grid A (Lines) back on top
$uq128 = Read-Json (Join-Path $Out "ui_script_q128guides.json")
$q128Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q128guides") "Demo.PcbDoc") "Board6/Data"))
$q128Saved = $true
foreach ($q128k in @("|GU0_TYPE=Line|", "|GU0_X1=-99408.4488mil|GU0_Y1=-", "|GU0_X2=100589.5512mil|", "|GU0_OX=590.5512mil|", "|GU1_TYPE=Point|GU1_COLOR=", "|GU1_X=196.8504mil|GU1_Y=1062.9921mil|", "|GR0_DRAWMODE=0|", "|GR0_PRIO=1|", "|GR1_PRIO=2|")) { $q128Saved = $q128Saved -and $q128Board.Contains($q128k) }
$q128Saved = $q128Saved -and (-not $q128Board.Contains("|GU2_"))
$q128Ok = $q128Saved -and ($uq128.ok -eq $true) -and ($uq128.steps_done -eq $uq128.steps_total)
$sheetsOk = $sheetsOk -and $q128Ok; Note-Sheets 'install_test.ps1:1726 $sheetsOk = $sheetsOk -and $q128Ok'
Write-Host "Q-128 q128guides $($uq128.ok) $($uq128.steps_done) / $($uq128.steps_total) $q128Saved"
# QUEUE Q-112: q112links - the link handed over to the running app; the saved Rules6: a Clearance rule from the
# built-in template (GAP=10mil), the sample's own (UNIQUEID SAMPLECL) gone, a PolygonConnect rule from the factory
# template (Q-130); the installer registered tracetium://
$uq112 = Read-Json (Join-Path $Out "ui_script_q112links.json")
$q112Rules = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q112links") "Demo.PcbDoc") "Rules6/Data"))
$q112Saved = $q112Rules.Contains("RULEKIND=Clearance") -and $q112Rules.Contains("GAP=10mil") -and (-not $q112Rules.Contains("SAMPLECL")) -and $deepLinkOk
# Q-130: New Rule of Polygon Connect Style from the measured factory template (N-046 DEF_20)
$q112Saved = $q112Saved -and $q112Rules.Contains("RULEKIND=PolygonConnect") -and $q112Rules.Contains("CONNECTSTYLE=Relief") -and $q112Rules.Contains("AIRGAPWIDTH=10mil") -and $q112Rules.Contains("POLYGONRELIEFANGLE=90 Angle")
$q112Ok = $q112Saved -and ($uq112.ok -eq $true) -and ($uq112.steps_done -eq $uq112.steps_total)
$sheetsOk = $sheetsOk -and $q112Ok; Note-Sheets 'install_test.ps1:1734 $sheetsOk = $sheetsOk -and $q112Ok'
Write-Host "Q-112 q112links $($uq112.ok) $($uq112.steps_done) / $($uq112.steps_total) $q112Saved"
# Q-127: the matched script made a Matched Lengths rule in the rules editor and saved - the file holds the record with
# the keys measured in RefEDA (N-046): RULEKIND=MatchedLengths, the typed tolerance, the factory check flags
$q127Text = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_matched") "Demo.PcbDoc") "Rules6/Data"))
$q127Ok = $q127Text.Contains("RULEKIND=MatchedLengths|") -and $q127Text.Contains("|TOLERANCE=123mil|CHECKNETSINDIFFPAIR=FALSE|CHECKDIFFPAIRVSDIFFPAIR=TRUE|") -and $q127Text.Contains("SCOPE1EXPRESSION=InNet('SIG') Or InNet('GND')|")
$sheetsOk = $sheetsOk -and $q127Ok; Note-Sheets 'install_test.ps1 Q-127 $sheetsOk = $sheetsOk -and $q127Ok'
Write-Host "Q-127 matched rule saved $q127Ok"
# QUEUE Q-113: q113dims - the saved Dimensions.PcbDoc: ONE dimension record left (the other exploded), its second
# reference attached to a pad; the exploded value string 12.70mm in Texts6
$uq113 = Read-Json (Join-Path $Out "ui_script_q113dims.json")
$q113File = Join-Path (Join-Path (Join-Path $Out "sample_q113dims") "Dimensions") "Dimensions.PcbDoc"
$q113Dims = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q113File "Dimensions6/Data"))
$q113Texts = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q113File "Texts6/Data"))
$q113Saved = ([regex]::Matches($q113Dims, "DIMENSIONKIND=").Count -eq 1) -and $q113Dims.Contains("REFERENCE1OBJECTSTRING=Pad") -and $q113Texts.Contains("12.70mm")
$q113Ok = $q113Saved -and ($uq113.ok -eq $true) -and ($uq113.steps_done -eq $uq113.steps_total)
$sheetsOk = $sheetsOk -and $q113Ok; Note-Sheets 'install_test.ps1:1744 $sheetsOk = $sheetsOk -and $q113Ok'
Write-Host "Q-113 q113dims $($uq113.ok) $($uq113.steps_done) / $($uq113.steps_total) $q113Saved"
# Q-137: q137kinds - the saved DimensionKinds.PcbDoc: seven dimension records left (the leader exploded, the
# radius free without its arc), arc 2 now named as arc 1, the diameter on the top of its smaller arc (500 + 170 mil), the leader's words in Texts6
$uq137 = Read-Json (Join-Path $Out "ui_script_q137kinds.json")
$q137File = Join-Path (Join-Path (Join-Path $Out "sample_q137kinds") "DimensionKinds") "DimensionKinds.PcbDoc"
$q137Dims = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q137File "Dimensions6/Data"))
$q137Texts = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q137File "Texts6/Data"))
$q137Saved = ([regex]::Matches($q137Dims, "DIMENSIONKIND=").Count -eq 7) -and (-not $q137Dims.Contains("DIMENSIONKIND=4|")) -and ($q137Dims -match "DIMENSIONKIND=3\|[^\x00]*\|REFERENCE0OBJECTSTRING=NoObject\|") -and $q137Dims.Contains("REFERENCE0PRIM=1|REFERENCE0OBJECTID=1|") -and (-not $q137Dims.Contains("REFERENCE0PRIM=2|REFERENCE0OBJECTID=1|")) -and $q137Dims.Contains("REFERENCE0POINTY=670mil") -and $q137Texts.Contains("Fiducial")
$q137Ok = $q137Saved -and ($uq137.ok -eq $true) -and ($uq137.steps_done -eq $uq137.steps_total)
$sheetsOk = $sheetsOk -and $q137Ok; Note-Sheets 'install_test.ps1 Q-137 $sheetsOk = $sheetsOk -and $q137Ok'
Write-Host "Q-137 q137kinds $($uq137.ok) $($uq137.steps_done) / $($uq137.steps_total) $q137Saved"
# QUEUE Q-131: q131dims - the saved Dimensions.PcbDoc: ONE dimension record (the other exploded) with its text moved
# by hand (TEXTPOSITION=Manual), both references free (NoObject) and turned to 31.228 degrees; the exploded string
# 12.70mm written in the dimension's TrueType font (Consolas, UTF-16 in Texts6)
$uq131 = Read-Json (Join-Path $Out "ui_script_q131dims.json")
$q131File = Join-Path (Join-Path (Join-Path $Out "sample_q131dims") "Dimensions") "Dimensions.PcbDoc"
$q131Dims = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q131File "Dimensions6/Data"))
$q131Texts = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q131File "Texts6/Data"))
$q131Consolas = [System.Text.Encoding]::GetEncoding(28591).GetString([System.Text.Encoding]::Unicode.GetBytes("Consolas"))
$q131Saved = (([regex]::Matches($q131Dims, [regex]::Escape("DIMENSIONKIND="))).Count -eq 1) -and $q131Dims.Contains("|TEXTPOSITION=Manual|") -and $q131Dims.Contains("|REFERENCE0OBJECTSTRING=NoObject|") -and $q131Dims.Contains("|REFERENCE1OBJECTSTRING=NoObject|") -and $q131Dims.Contains("|ANGLE= 3.12280000000000E+0001") -and $q131Texts.Contains("12.70mm") -and $q131Texts.Contains($q131Consolas)
$q131Ok = $q131Saved -and ($uq131.ok -eq $true) -and ($uq131.steps_done -eq $uq131.steps_total)
$sheetsOk = $sheetsOk -and $q131Ok; Note-Sheets 'install_test.ps1:1756 $sheetsOk = $sheetsOk -and $q131Ok'
Write-Host "Q-131 q131dims $($uq131.ok) $($uq131.steps_done) / $($uq131.steps_total) $q131Saved"
# QUEUE Q-176 (N-072): q176ttgrid - dimension 0 of Dimensions.PcbDoc moved to Top Overlay with an installed TrueType
# face, Gerber written: every region vertex of silk_top.gbr (the glyphs of its 2 mm text; the dimension lines are
# draws) lies on the reference grid - a whole multiple of the unit round(787402 / 1200) = 656 coords = 1666.24 nm from
# the first vertex, within the 1 nm rounding of the file (%FSLAX46Y46*% mm = whole nm)
$uq176 = Read-Json (Join-Path $Out "ui_script_q176ttgrid.json")
$q176File = Join-Path (Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_q176ttgrid") "Dimensions") "Project Outputs for Dimensions") "Gerber") "silk_top.gbr"
$q176Text = if (Test-Path $q176File) { (Get-Content -Raw $q176File) -replace "`r", "" -replace "`n", "" } else { "" }
$q176V = New-Object System.Collections.Generic.List[object]
$q176In = $false; [long]$q176X = 0; [long]$q176Y = 0
foreach ($q176S in $q176Text.Split('*')) {
    if ($q176S -eq "G36") { $q176In = $true }
    elseif ($q176S -eq "G37") { $q176In = $false }
    elseif ($q176S -match '^(?:G0?1)?(?:X(-?\d+))?(?:Y(-?\d+))?D0?[12]$' -and ($Matches[1] -or $Matches[2])) {
        if ($Matches[1]) { $q176X = [long]$Matches[1] }
        if ($Matches[2]) { $q176Y = [long]$Matches[2] }
        if ($q176In) { $q176V.Add(@($q176X, $q176Y)) }
    }
}
$q176U = 656 * 2.54
$q176Off = 99.0
if ($q176V.Count -gt 0) {
    $q176Off = 0.0
    foreach ($q176P in $q176V) {
        foreach ($q176D in @(($q176P[0] - $q176V[0][0]), ($q176P[1] - $q176V[0][1]))) {
            $q176E = [math]::Abs($q176D - [math]::Round($q176D / $q176U) * $q176U)
            if ($q176E -gt $q176Off) { $q176Off = $q176E }
        }
    }
}
$q176Saved = ($q176V.Count -ge 40) -and ($q176Off -le 1.5)
$q176Ok = $q176Saved -and ($uq176.ok -eq $true) -and ($uq176.steps_done -eq $uq176.steps_total)
$sheetsOk = $sheetsOk -and $q176Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q176Ok'
Write-Host "Q-176 q176ttgrid $($uq176.ok) $($uq176.steps_done) / $($uq176.steps_total) $q176Saved $($q176V.Count) $([math]::Round($q176Off, 3))"
# QUEUE Q-045: connection lines (connlines), their live move with a dragged part (connmove), Ctrl+click net highlight
# (nethighlight) - the scripts check drawn / hidden line counts and the highlight through the app's own paint report
$uq45l = Read-Json (Join-Path $Out "ui_script_connlines.json")
$uq45m = Read-Json (Join-Path $Out "ui_script_connmove.json")
$uq45h = Read-Json (Join-Path $Out "ui_script_nethighlight.json")
$q045Ok = $true
foreach ($q45u in @($uq45l, $uq45m, $uq45h)) { $q045Ok = $q045Ok -and ($q45u.ok -eq $true) -and ($q45u.steps_done -eq $q45u.steps_total) }
$sheetsOk = $sheetsOk -and $q045Ok; Note-Sheets 'install_test.ps1:1765 $sheetsOk = $sheetsOk -and $q045Ok'
Write-Host "Q-045 connlines $($uq45l.ok) connmove $($uq45m.ok) nethighlight $($uq45h.ok)"
# QUEUE Q-093: the N menu, right-click > Net Actions > Hide Nets, single-layer mode and View Configuration > All
# Connections in Single Layer Mode (connswitch); saved: only the DP_P record of Nets6 says VISIBLE=FALSE
$uq93 = Read-Json (Join-Path $Out "ui_script_connswitch.json")
$q93Nets = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_connswitch") "Demo.PcbDoc") "Nets6/Data"))
$q93Hidden = @()
foreach ($q93c in ($q93Nets -split "\|NAME=" | Select-Object -Skip 1)) { if ($q93c.Contains("|VISIBLE=FALSE")) { $q93Hidden += (($q93c -split "\|")[0]) } }
$q093Ok = (($q93Hidden | Sort-Object) -join ",") -eq "DP_P" -and ($uq93.ok -eq $true) -and ($uq93.steps_done -eq $uq93.steps_total)
$sheetsOk = $sheetsOk -and $q093Ok; Note-Sheets 'install_test.ps1:1774 $sheetsOk = $sheetsOk -and $q093Ok'
Write-Host "Q-093 connswitch $($uq93.ok) $($uq93.steps_done) / $($uq93.steps_total) hidden $($q93Hidden -join ',')"
# QUEUE Q-091 (R3, MCP server): ui-script mcp_m1 is an MCP client that starts the installed program with --mcp and
# drives it through tool calls only (its 26 steps are in the report). Checked here: what the tools SAVED - the new
# project's sheet holds 20 RES annotated R1 .. R20, 21 wires, the two net labels and the two power ports; the board
# document exists; the outputs of the sample board are in its outputs folder; nothing was written above the project.
$umcp = Read-Json (Join-Path $Out "ui_script_mcp_m1.json")
$mcpDir = Join-Path $Out "sample_mcp"
$mcpM1 = Join-Path (Join-Path $mcpDir "McpWork") "M1"
$mcpSch = Join-Path $mcpM1 "Main.SchDoc"
$mcpText = if (Test-Path $mcpSch) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($mcpSch)) } else { "" }
$mcpPrjF = Join-Path $mcpM1 "M1.PrjPcb"
$mcpPrj = if (Test-Path $mcpPrjF) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($mcpPrjF)) } else { "" }
$mcpRes = 0; $mcpDes = @(); $mcpLbl = @(); $mcpPp = @(); $mcpWires = 0
foreach ($mcpR in ($mcpText -split "\|RECORD=" | Select-Object -Skip 1)) {
    $mcpRec = (($mcpR -split [char]0)[0]) + "|"
    $mcpT = if ($mcpRec -match "(?i)\|Text=([^|]*)\|") { $Matches[1] } else { "" }
    if ($mcpRec.StartsWith("1|") -and ($mcpRec -match "(?i)\|LibReference=RES\|")) { $mcpRes += 1 }
    if ($mcpRec.StartsWith("34|")) { $mcpDes += $mcpT }
    if ($mcpRec.StartsWith("25|")) { $mcpLbl += $mcpT }
    if ($mcpRec.StartsWith("17|")) { $mcpPp += $mcpT }
    if ($mcpRec.StartsWith("27|")) { $mcpWires += 1 }
}
$mcpSaved = @(
    ($mcpRes -eq 20),
    ((($mcpDes | Sort-Object) -join ",") -eq ((1..20 | ForEach-Object { "R$_" } | Sort-Object) -join ",")),
    ($mcpWires -eq 21),
    ((($mcpLbl | Sort-Object) -join ",") -eq "MID_A,MID_B"),
    ((($mcpPp | Sort-Object) -join ",") -eq "GND,GND,VCC"),
    ((Test-Path (Join-Path $mcpM1 "Main.PcbDoc")) -and (Test-Path (Join-Path (Join-Path $mcpM1 "Project Outputs for M1") "Gerber"))),
    (Test-Path (Join-Path (Join-Path $mcpDir "Project Outputs for Demo") "Gerber")),
    (-not (Test-Path (Join-Path (Join-Path $mcpDir "McpWork") "Escaped.SchDoc"))),
    # Q-162 (D-079): create_project without a location wrote into <Documents>/Tracetium/Projects (the test's Documents
    # folder), and nothing went into the folder that is neither that nor an --mcp-root folder
    (Test-Path (Join-Path $mcpDir "McpDocuments\Tracetium\Projects\First\First.PrjPcb")),
    ((Test-Path (Join-Path $mcpDir "McpOutside")) -and (@(Get-ChildItem (Join-Path $mcpDir "McpOutside") -Force).Count -eq 0)),
    # Q-442: the project file does not end with a document section (the reference tool leaves out a sheet there)
    ($mcpPrj.Contains("`r`n[Document2]`r`n") -and $mcpPrj.Contains("`r`n[Configuration1]`r`nName=`r`n") -and ($mcpPrj.LastIndexOf("`r`n[Document") -lt $mcpPrj.LastIndexOf("`r`n[")))
)
$mcpOk = (@($mcpSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($umcp.ok -eq $true) -and ($umcp.steps_done -eq $umcp.steps_total)
$sheetsOk = $sheetsOk -and $mcpOk; Note-Sheets 'install_test.ps1:1806 $sheetsOk = $sheetsOk -and $mcpOk'
Write-Host "Q-091 mcp_m1 $($umcp.ok) $($umcp.steps_done)/$($umcp.steps_total) saved $($mcpSaved -join ',')"
# QUEUE Q-091 phase 9 (the MCP tools on a native KiCad project): ui-script mcp_kicad is an MCP client like mcp_m1; its
# project is the KiCad sample in a folder of its own. Checked here: what the tools SAVED - load.kicad_sch keeps its
# format line and holds R4 = 5k6, the label SENSE and one more wire, and no power symbol (that save was refused);
# demo.kicad_pcb keeps its format line and holds one more via, one more segment and a second zone (the new pour is
# saved since Q-120 part 4; the save with a free pad on the board was refused); the root sheet and the project file keep their text; the Gerber files are in the project's own
# outputs folder.
$umcpk = Read-Json (Join-Path $Out "ui_script_mcp_kicad.json")
$mcpkDir = Join-Path $Out "sample_mcp_kicad"
function McpK-Text([string]$Name) { $mcpkP = Join-Path $mcpkDir $Name; if (Test-Path -LiteralPath $mcpkP) { return [System.IO.File]::ReadAllText($mcpkP).Replace("`r", "") } else { return "" } }
function McpK-Count([string]$Text, [string]$What) { return ([regex]::Matches($Text, [regex]::Escape($What))).Count }
$mcpkL = McpK-Text "load.kicad_sch"; $mcpkB = McpK-Text "demo.kicad_pcb"; $mcpkR = McpK-Text "demo.kicad_sch"
$mcpkSaved = @(
  $mcpkL.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  ($mcpkL.Contains('(property "Value" "5k6"') -and (-not $mcpkL.Contains('"4k7"'))),
  (((McpK-Count $mcpkL '(label "SENSE"') -eq 1) -and ((McpK-Count $mcpkL '(wire (pts') -eq 3)),
  ((-not $mcpkL.Contains('power:')) -and ((McpK-Count $mcpkL '(global_label ') -eq 0)),
  $mcpkB.StartsWith('(kicad_pcb (version 20221018) (generator pcbnew)'),
  (((McpK-Count $mcpkB '(via ') -eq 2) -and ((McpK-Count $mcpkB '(segment ') -eq 7) -and ((McpK-Count $mcpkB '(zone ') -eq 2) -and (-not $mcpkB.Contains('(pad "MH1"'))),
  (((McpK-Count $mcpkR '(wire (pts') -eq 9) -and ((McpK-Count $mcpkR '(label ') -eq 2) -and ((McpK-Count (McpK-Text "demo.kicad_pro") "`n") -eq 6)),
  (Test-Path -LiteralPath (Join-Path (Join-Path (Join-Path $mcpkDir "Project Outputs for demo") "Gerber") "copper_l1.gbr"))
)
$mcpkOk = (@($mcpkSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($mcpkSaved.Count -eq 8) -and ($umcpk.ok -eq $true) -and ($umcpk.steps_done -eq $umcpk.steps_total)
$sheetsOk = $sheetsOk -and $mcpkOk; Note-Sheets 'install_test.ps1:1830 $sheetsOk = $sheetsOk -and $mcpkOk'
Write-Host "Q-091 mcp_kicad $($umcpk.ok) $($umcpk.steps_done)/$($umcpk.steps_total) saved $($mcpkSaved -join ',')"
# QUEUE Q-302 step 4 + Q-330 (R14 phases 1 and 3, MCP footprint_wizard + create_symbol): ui-script mcp_lib is an MCP
# client like mcp_m1. Checked here: what the tools SAVED - the new project lists the footprint library footprint_wizard
# made and the schematic library create_symbol made, the footprint library holds Chip 0805, SOIC-8, SOT-23 and QFN-16,
# CAP and LED carry the Chip 0805 footprint model, the sheet holds two CAP and one LED annotated C1, C2, D1, and the
# board holds the three parts with that footprint from Lib.PcbLib.
$umlib = Read-Json (Join-Path $Out "ui_script_mcp_lib.json")
$mlibDir = Join-Path (Join-Path (Join-Path $Out "sample_mcp_lib") "McpWork") "Lib"
$mlibLib = Join-Path $mlibDir "Lib.SchLib"
$mlibPrj = Join-Path $mlibDir "Lib.PrjPcb"
$mlibSch = Join-Path $mlibDir "Main.SchDoc"
$mlibPrjText = if (Test-Path -LiteralPath $mlibPrj) { [System.IO.File]::ReadAllText($mlibPrj) } else { "" }
$mlibModels = $false
if (Test-Path -LiteralPath $mlibLib) {
    $mlibModels = $true
    foreach ($mlibPart in @("CAP", "LED")) {
        $mlibData = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $mlibLib "$mlibPart/Data")).ToLowerInvariant()
        if (-not $mlibData.Contains("|modelname=capc2013x60n")) { $mlibModels = $false }
    }
}
$mlibFp = Join-Path $mlibDir "Lib.PcbLib"
$mlibFps = $false
if (Test-Path -LiteralPath $mlibFp) {
    $mlibFps = $true
    foreach ($mlibName in @("CAPC2013X60N", "SOIC127P600X175-8N", "SOT23_3N", "QFN16_EP")) {
        if ((Get-CfbStream $mlibFp "$mlibName/Data").Length -eq 0) { $mlibFps = $false }
    }
}
$mlibPcb = Join-Path $mlibDir "Main.PcbDoc"
$mlibComp = if (Test-Path -LiteralPath $mlibPcb) { [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $mlibPcb "Components6/Data")) } else { "" }
$mlibText = if (Test-Path -LiteralPath $mlibSch) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($mlibSch)) } else { "" }
$mlibRefs = @(); $mlibDes = @()
foreach ($mlibR in ($mlibText -split "\|RECORD=" | Select-Object -Skip 1)) {
    $mlibRec = (($mlibR -split [char]0)[0]) + "|"
    if ($mlibRec.StartsWith("1|") -and ($mlibRec -match "(?i)\|LibReference=([^|]*)\|")) { $mlibRefs += $Matches[1] }
    if ($mlibRec.StartsWith("34|") -and ($mlibRec -match "(?i)\|Text=([^|]*)\|")) { $mlibDes += $Matches[1] }
}
# Q-301 step 8: import_library_items put C_0603_v7 (.kicad_mod) into Lib.PcbLib and TWO_PIN (.kicad_sym) into
# Lib.SchLib with that footprint model.
$mlibImpFp = (Test-Path -LiteralPath $mlibFp) -and ((Get-CfbStream $mlibFp "C_0603_v7/Data").Length -gt 0)
$mlibImpSym = (Test-Path -LiteralPath $mlibLib) -and ([System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $mlibLib "TWO_PIN/Data")).ToLowerInvariant().Contains("|modelname=c_0603_v7"))
# Q-377: the parts create_symbol made keep their solid body (RECORD=14) before the first binary pin record (kind byte 1)
# in the part's Data stream - a sheet is painted in record order, a body after the pins covered the pin names.
function Test-Q377BodyFirst([byte[]]$D) {
    $o = 0; $i = 0; $body = -1; $pin = -1
    while ($o + 4 -le $D.Length) {
        $n = [int]$D[$o] + ([int]$D[$o + 1] -shl 8) + ([int]$D[$o + 2] -shl 16); $k = $D[$o + 3]
        if (($k -eq 1) -and ($pin -lt 0)) { $pin = $i }
        if (($k -eq 0) -and ($body -lt 0) -and ($n -ge 11) -and ($o + 4 + $n -le $D.Length)) {
            if ([System.Text.Encoding]::GetEncoding(28591).GetString($D, $o + 4, 11) -ceq "|RECORD=14|") { $body = $i }
        }
        $o += 4 + $n; $i += 1
    }
    return (($body -ge 0) -and ($pin -ge 0) -and ($body -lt $pin))
}
$mlibBodyFirst = $false
if (Test-Path -LiteralPath $mlibLib) {
    $mlibBodyFirst = $true
    foreach ($mlibPart in @("CAP", "LED")) {
        if (-not (Test-Q377BodyFirst ([byte[]](Get-CfbStream $mlibLib "$mlibPart/Data")))) { $mlibBodyFirst = $false }
    }
}
# Q-329: the part's comment is its record 41 right after the designator (34); a part without one keeps "*".
$mlibComments = $false
if (Test-Path -LiteralPath $mlibLib) {
    $mlibComments = $true
    foreach ($mlibPart in @(@("CAP", "TEXT=100n"), @("LED", "TEXT=*"), @("TWO_PIN", "TEXT=TWO_PIN"))) {
        $mlibData = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $mlibLib "$($mlibPart[0])/Data"))
        $mlibWant = "\|RECORD=34\|[^\x00]*\x00[\s\S]{4}\|RECORD=41\|INDEXINSHEET=-1\|OWNERPARTID=-1\|[^\x00]*\|COLOR=8388608\|FONTID=1\|" + [regex]::Escape($mlibPart[1]) + "\|NAME=Comment\|UNIQUEID="
        if (-not ($mlibData -cmatch $mlibWant)) { $mlibComments = $false }
    }
}
# the impedance tools: the ESR they were given and the load are in the setup saved beside the sample
$mlibZFile = Join-Path (Join-Path (Join-Path $Out "sample_mcp_lib") "PowerPlanes") "PowerPlanes.TrPdn"
$mlibZ = $false
if (Test-Path -LiteralPath $mlibZFile) {
    $mlibZSet = @((Read-Json $mlibZFile).impedance)
    $mlibZEsr = @($mlibZSet[0].capacitors | ForEach-Object { $_.esr_uohm }) -join ","
    $mlibZ = ($mlibZSet.Count -eq 1) -and ($mlibZSet[0].load.designator -eq "U1") -and ($mlibZEsr -eq "5000,20000,20000,20000")
}
$mlibSaved = @(
    $mlibPrjText.Contains("DocumentPath=Lib.SchLib"),
    $mlibPrjText.Contains("DocumentPath=Lib.PcbLib"),
    $mlibFps,
    $mlibModels,
    ((($mlibRefs | Sort-Object) -join ",") -eq "CAP,CAP,LED"),
    ((($mlibDes | Sort-Object) -join ",") -eq "C1,C2,D1"),
    ((([regex]::Matches($mlibComp, "\|PATTERN=CAPC2013X60N\|")).Count -eq 3) -and (([regex]::Matches($mlibComp, "\|SOURCEFOOTPRINTLIBRARY=Lib\.PcbLib\|")).Count -eq 3)),
    $mlibImpFp,
    $mlibImpSym,
    $mlibBodyFirst,
    $mlibComments,
    $mlibZ
)
$mlibOk = (@($mlibSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($mlibSaved.Count -eq 12) -and ($umlib.ok -eq $true) -and ($umlib.steps_done -eq $umlib.steps_total)
$sheetsOk = $sheetsOk -and $mlibOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mlibOk'
Write-Host "Q-302/Q-330 mcp_lib $($umlib.ok) $($umlib.steps_done)/$($umlib.steps_total) saved $($mlibSaved -join ',')"
# QUEUE Q-430: ui-script mcp_harness is an MCP client that calls harness_library_summary, connector_family, mating_parts
# and contact_options of the installed app on the synthetic board and harness library of hlmate, without and with the
# library in Preferences. The tools only read: the board and the library keep the bytes this script wrote (Set-Content
# ends every line with CRLF, so the hashes differ from install_test.sh's LF text).
$umhl = Read-Json (Join-Path $Out "ui_script_mcp_harness.json")
$mhlSha = [System.Security.Cryptography.SHA256]::Create()
function Mhl-Sha([string]$Name) { $mhlP = Join-Path (Join-Path $Out "sample_mcp_harness") $Name; if (Test-Path -LiteralPath $mhlP) { return (($mhlSha.ComputeHash([System.IO.File]::ReadAllBytes($mhlP)) | ForEach-Object { $_.ToString('x2') }) -join '') } else { return "" } }
$mhlSame = @(
  ((Mhl-Sha "demo.kicad_pcb") -eq 'acf6bb83182bfcf6bba13066c22151c0f6643a645964f3321efbaca4596a78fe'),
  ((Mhl-Sha "Syn.TrHlib") -eq '8ee719797248dfb4ace71e1a4c01ba3c3f83469dd560f894f6fd706ea4218ff7')
)
$mhlOk = (@($mhlSame | Where-Object { $_ -ne $true }).Count -eq 0) -and ($mhlSame.Count -eq 2) -and ($umhl.ok -eq $true) -and ($umhl.steps_done -eq $umhl.steps_total) -and ($umhl.steps_total -eq 7)
$sheetsOk = $sheetsOk -and $mhlOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mhlOk'
Write-Host "Q-430 mcp_harness $($umhl.ok) $($umhl.steps_done)/$($umhl.steps_total) unchanged $($mhlSame -join ',')"
# QUEUE Q-094 phases 2, 3, 5, 6: a native KiCad project opened by path, its sheets (kicad_sch) and its board (kicad_pcb).
# kicad_sch drags R4 on the child sheet and saves: load.kicad_sch must be the patched KiCad file (same format line,
# the symbol and its value field 7.62 mm further left, the two wires re-shaped into four). Then a field is added to
# R4, saved, renamed to MPN and saved: the file holds the field once, under its new name. kicad_pcb drags the via
# 2 mm down with the router and saves: demo.kicad_pcb keeps its format line, its four footprints and its zone, the
# via stands at (118, 66) with its size and drill as written before, seven track pieces are left. The project file
# and the root sheet keep their bytes: SHA-256 of the text without carriage returns
$uq94s = Read-Json (Join-Path $Out "ui_script_kicad_sch.json")
$uq94p = Read-Json (Join-Path $Out "ui_script_kicad_pcb.json")
$q94Dir = Join-Path $Out "sample_kicad"
$q94Want = [ordered]@{ "demo.kicad_pro" = "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098"; "demo.kicad_sch" = "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707" }
$q94Sha = [System.Security.Cryptography.SHA256]::Create()
$kicadUntouched = @()
foreach ($q94n in $q94Want.Keys) {
  $q94t = [System.IO.File]::ReadAllText((Join-Path $q94Dir $q94n)).Replace("`r", "")
  $q94h = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94t)))).Replace("-", "").ToLower()
  $kicadUntouched += ($q94h -eq $q94Want[$q94n])
}
function Q94-Count([string]$Text, [string]$What) { return ([regex]::Matches($Text, [regex]::Escape($What))).Count }
$q94Load = [System.IO.File]::ReadAllText((Join-Path $q94Dir "load.kicad_sch")).Replace("`r", "")
$kicadSaved = @(
  $q94Load.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  $q94Load.Contains('(symbol (lib_id "syn:R") (at 93.98 54.61 0) (unit 1)'),
  $q94Load.Contains('(property "Value" "4k7" (at 96.52 55.88 0)'),
  ((Q94-Count $q94Load '(wire (pts') -eq 4),
  ((Q94-Count $q94Load '(uuid ') -eq 11),
  (((Q94-Count $q94Load '(property "MPN" "" (at 93.98 54.61 ') -eq 1) -and (-not $q94Load.Contains('Parameter1')))
)
# (QUEUE Q-120: the dragged via keeps its list - the id it had in the file; the router rebuilds a dragged via and
# its tracks as new objects, the writer gives each the list of the deleted object it replaces)
$q94Pcb = [System.IO.File]::ReadAllText((Join-Path $q94Dir "demo.kicad_pcb")).Replace("`r", "")
$kicadBoardSaved = @(
  $q94Pcb.StartsWith('(kicad_pcb (version 20221018) (generator pcbnew)'),
  $q94Pcb.Contains('(via (at 118 66) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))'),
  # Q-115: the via placed on the 0.5 mm grid at (104.5, 70.5) mm is saved with exactly these numbers (1 nm grid)
  (((Q94-Count $q94Pcb '(via ') -eq 2) -and $q94Pcb.Contains('(via (at 104.5 70.5) (size ')),
  ((Q94-Count $q94Pcb '(segment ') -eq 7),
  ((Q94-Count $q94Pcb '(footprint ') -eq 4),
  $q94Pcb.Contains('(zone (net 1) (net_name "GND") (layer "B.Cu")'),
  $q94Pcb.Contains('(at 110 60 90)')
)
$kicadFiles = @(Get-ChildItem -Path $q94Dir -File | Where-Object { $_.Name -like "*kicad*" } | ForEach-Object { $_.Name } | Sort-Object)
$q094Ok = ($uq94s.ok -eq $true) -and ($uq94s.steps_done -eq $uq94s.steps_total) -and ($uq94p.ok -eq $true) -and ($uq94p.steps_done -eq $uq94p.steps_total) -and (-not ($kicadUntouched -contains $false)) -and ($kicadUntouched.Count -eq 2) -and (-not ($kicadSaved -contains $false)) -and (-not ($kicadBoardSaved -contains $false)) -and ($kicadFiles.Count -eq 4)
$sheetsOk = $sheetsOk -and $q094Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094Ok'
Write-Host "Q-094 kicad_sch $($uq94s.ok) kicad_pcb $($uq94p.ok) saved sheet $kicadSaved saved board $kicadBoardSaved files untouched $kicadUntouched $kicadFiles"
# QUEUE Q-094 phase 5, turned symbols (kicad_turn, the same sample in its own folder): R3 of the root sheet turned with
# Space and mirrored with X, then Ctrl+S - the saved demo.kicad_sch keeps its format line and R1, R3 has the new angle
# (a resistor mirrored after a quarter turn is the resistor turned the other way: 270, no mirror list) and its two
# shown fields went round with it; the child sheet keeps its bytes
$uq94t = Read-Json (Join-Path $Out "ui_script_kicad_turn.json")
$q94tDir = Join-Path $Out "sample_kicad_turn"
$q94tRoot = [System.IO.File]::ReadAllText((Join-Path $q94tDir "demo.kicad_sch")).Replace("`r", "")
$q94tLoad = [System.IO.File]::ReadAllText((Join-Path $q94tDir "load.kicad_sch")).Replace("`r", "")
$q94tHash = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94tLoad)))).Replace("-", "").ToLower()
$kicadTurned = @(
  $q94tRoot.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  $q94tRoot.Contains('(symbol (lib_id "syn:R") (at 114.3 72.39 270) (unit 1)'),
  $q94tRoot.Contains('(property "Reference" "R3" (at 115.57 69.85 0)'),
  $q94tRoot.Contains('(property "Value" "1k" (at 113.03 69.85 0)'),
  $q94tRoot.Contains('(symbol (lib_id "syn:R") (at 101.6 54.61 0) (unit 1)'),
  ((Q94-Count $q94tRoot '(mirror ') -eq 0),
  ((Q94-Count $q94tRoot '(justify right)') -eq 2),
  ($q94tHash -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47")
)
$q094tOk = ($uq94t.ok -eq $true) -and ($uq94t.steps_done -eq $uq94t.steps_total) -and (@($kicadTurned | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094tOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094tOk'
Write-Host "Q-094 kicad_turn $($uq94t.ok) $($uq94t.steps_done)/$($uq94t.steps_total) saved sheet $kicadTurned"
# QUEUE Q-094 phase 6, a footprint moved to the other side (kicad_flip, the KiCad sample with its board in its own
# folder): R1 (front) set to Bottom Layer and R2 (back) set to Top Layer in Properties, then Ctrl+S - the saved
# demo.kicad_pcb keeps its format line; R1 is a footprint of the back (layer B.Cu, its texts on B.* with the y
# negated, the angle negated and (justify mirror), its pads on B.Cu / B.Paste / B.Mask), R2 a footprint of the
# front (angle 180 - 180, no mirror word, pads at 180 - 180); the whole file is the expected text (every other list
# keeps its bytes) and the three other files of the project keep theirs
$uq94f = Read-Json (Join-Path $Out "ui_script_kicad_flip.json")
$q94fDir = Join-Path $Out "sample_kicad_flip"
function Q94f-Text([string]$Name) { return [System.IO.File]::ReadAllText((Join-Path $q94fDir $Name)).Replace("`r", "") }
function Q94f-Hash([string]$Text) { return ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($Text)))).Replace("-", "").ToLower() }
$q94fPcb = Q94f-Text "demo.kicad_pcb"
$kicadFlipped = @(
  $q94fPcb.StartsWith('(kicad_pcb (version 20221018) (generator pcbnew)'),
  $q94fPcb.Contains('(footprint "syn:R_0603" (layer "B.Cu")' + "`n" + '    (tstamp 30000000-0000-4000-8000-000000000001)' + "`n" + '    (at 110 60 90)'),
  $q94fPcb.Contains('(fp_text reference "R1" (at 0 1.43 270) (layer "B.SilkS")' + "`n" + '        (effects (font (size 1 1) (thickness 0.15)) (justify mirror))'),
  $q94fPcb.Contains('(pad "1" smd roundrect (at -0.825 0 90) (size 0.8 0.95) (layers "B.Cu" "B.Paste" "B.Mask") (roundrect_rratio 0.25)' + "`n" + '      (net 2 "VIN")'),
  $q94fPcb.Contains('(footprint "syn:R_0603" (layer "F.Cu")' + "`n" + '    (tstamp 30000000-0000-4000-8000-000000000011)' + "`n" + '    (at 120 60 0)'),
  $q94fPcb.Contains('(fp_text reference "R2" (at 0 -1.43) (layer "F.SilkS")' + "`n" + '        (effects (font (size 1 1) (thickness 0.15)))'),
  $q94fPcb.Contains('(pad "2" smd roundrect (at 0.825 0 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)' + "`n" + '      (net 1 "GND")'),
  ((Q94-Count $q94fPcb '(justify mirror)') -eq 2),
  ((Q94f-Hash $q94fPcb) -eq "2ec16699c78c5d0afacf364eb9ad6193ff825c673dec45837ddd308243d288d1"),
  (((Q94f-Hash (Q94f-Text "demo.kicad_pro")) -eq "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098") -and ((Q94f-Hash (Q94f-Text "demo.kicad_sch")) -eq "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707") -and ((Q94f-Hash (Q94f-Text "load.kicad_sch")) -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"))
)
$q094fOk = ($uq94f.ok -eq $true) -and ($uq94f.steps_done -eq $uq94f.steps_total) -and (@($kicadFlipped | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094fOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094fOk'
Write-Host "Q-094 kicad_flip $($uq94f.ok) $($uq94f.steps_done)/$($uq94f.steps_total) saved board $kicadFlipped"
# QUEUE Q-094, a board with a writing defect of the other program (kicad_glued; a board of its own, opened alone):
# glued.kicad_pcb holds (curved_edges no)filter_ratio 0.9) twice (an opening parenthesis is missing - a 9.0 release
# wrote that into a public demo board and the other program's tools load it). The via dragged 2 mm down, Ctrl+S - the
# saved file keeps its format lines and both defect places, the via is at its new point with its tracks re-shaped by
# the router; everything before the tracks (the footprints with the defect) and the zone after them keep their bytes
$uq94g = Read-Json (Join-Path $Out "ui_script_kicad_glued.json")
$q94gPcb = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_kicad_glued") "glued.kicad_pcb")).Replace("`r", "")
$kicadGlued = @(
  $q94gPcb.StartsWith('(kicad_pcb' + "`n`t" + '(version 20260206)' + "`n`t" + '(generator "pcbnew")' + "`n`t" + '(generator_version "10.0")'),
  ((Q94-Count $q94gPcb ("`t`t`t`t" + '(curved_edges no)filter_ratio 0.9)' + "`n`t`t`t" + '(enabled yes)')) -eq 2),
  (((Q94-Count $q94gPcb ')') - (Q94-Count $q94gPcb '(')) -eq 2),
  ($q94gPcb.Contains("`t" + '(via' + "`n`t`t" + '(at 118 66)' + "`n") -and ((Q94-Count $q94gPcb ("`t" + '(via' + "`n")) -eq 1)),
  ((Q94f-Hash $q94gPcb.Substring(0, $q94gPcb.IndexOf("`t" + '(segment' + "`n"))) -eq "dfbeaedbe943cfedc5f7ea8f13de7cdfaee63f6eeb9d89acebb4001db5ebea3a"),
  ((Q94f-Hash $q94gPcb.Substring($q94gPcb.IndexOf("`t" + '(zone' + "`n"))) -eq "11e8bd5349479ce37e559c81f33f3c48237030e70488c3b626a0c7668406f098")
)
$q094gOk = ($uq94g.ok -eq $true) -and ($uq94g.steps_done -eq $uq94g.steps_total) -and (@($kicadGlued | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094gOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094gOk'
Write-Host "Q-094 kicad_glued $($uq94g.ok) $($uq94g.steps_done)/$($uq94g.steps_total) saved board $kicadGlued"
# QUEUE Q-120 part 4 (kicad_gfx; graphics, texts and zones saved into a KiCad board - the synthetic board with its zone
# FILLED, in a folder of its own): on F.SilkS a line (101, 74) - (105, 74) mm and a string at (101, 60) mm placed, the
# file's own text dragged 2 mm up, the zone dragged 2 mm right, a second zone placed on F.Cu, Ctrl+S. The saved file
# keeps its format line; the line is a gr_line and the string a gr_text in the file's own form (the string anchored at
# its lower left corner); the file's text and the zone outline are at their new places; the moved zone lost its
# stored fill (no filled_polygon, no "fill yes") and a second zone list is there. Part 4c: R1 copied and pasted 8 mm
# below itself is a third resistor footprint list - a copy of R1's list under the reference R3 with ids of its own
$uq120g = Read-Json (Join-Path $Out "ui_script_kicad_gfx.json")
$q120g = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_kicad_gfx") "demo.kicad_pcb")).Replace("`r", "")
$q120gNl = "`n" + '        '
$kicadGfx = @(
  $q120g.StartsWith('(kicad_pcb (version 20221018) (generator pcbnew)'),
  $q120g.Contains('  (gr_line (start 101 74) (end 105 74)' + "`n" + '    (stroke (width 0.254) (type solid)) (layer "F.SilkS") (tstamp '),
  ($q120g.Contains('  (gr_text "String" (at 101 60) (layer "F.SilkS") (tstamp ') -and ((Q94-Count $q120g '(justify left bottom))') -eq 1)),
  $q120g.Contains('  (gr_text "Tracetium" (at 115 71) (layer "F.SilkS") (tstamp 30000000-0000-4000-8000-000000000047)'),
  $q120g.Contains('(xy 103 51)' + $q120gNl + '(xy 118 51)' + $q120gNl + '(xy 118 56)' + $q120gNl + '(xy 103 56)'),
  ((-not $q120g.Contains('(filled_polygon')) -and (-not $q120g.Contains('(fill yes')) -and ((Q94-Count $q120g '(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))') -eq 2)),
  (((Q94-Count $q120g '  (zone (net ') -eq 2) -and $q120g.Contains('  (zone (net 0) (net_name "") (layer "F.Cu") (tstamp ') -and $q120g.Contains('(xy 118 66)' + $q120gNl + '(xy 128 66)' + $q120gNl + '(xy 128 74)' + $q120gNl + '(xy 118 74)')),
  (((Q94-Count $q120g '(footprint ') -eq 5) -and ((Q94-Count $q120g '(segment ') -eq 6) -and ((Q94-Count $q120g '(gr_line ') -eq 5) -and ((Q94-Count $q120g '(gr_text ') -eq 2)),
  (((Q94-Count $q120g ('  (footprint "syn:R_0603" (layer "F.Cu")' + "`n")) -eq 2) -and $q120g.Contains('    (at 110 68 90)' + "`n") -and $q120g.Contains('    (fp_text reference "R3" (at 0 -1.43 90) (layer "F.SilkS")') -and ((Q94-Count $q120g 'tstamp 30000000-0000-4000-8000-000000000001)') -eq 1))
)
$q120gOk = ($uq120g.ok -eq $true) -and ($uq120g.steps_done -eq $uq120g.steps_total) -and (@($kicadGfx | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q120gOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q120gOk'
Write-Host "Q-120 kicad_gfx $($uq120g.ok) $($uq120g.steps_done)/$($uq120g.steps_total) saved board $kicadGfx"
# QUEUE Q-120 part 5 (kicad_eco; Design > Update PCB Document on a KiCad project - two sheets with R1 ... R4, a board
# with R1, R2, J1 and H1 and the footprint library folder syn.pretty named by an fp-lib-table): the change order of
# 13 rows validated, the two removals enabled, executed, Ctrl+S, the project closed and opened again - no differences.
# The saved board keeps its format line and holds four syn:R_0603 footprints (two of them new, from the library file,
# under the references R3 and R4 - the library's placeholder REF** is nowhere), each linked to its symbol by a path,
# and neither the connector nor the slot footprint; the copper of the board is all there (6 segments, the via, the
# zone); the pads of R3 and R4 carry the nets of the sheets and both footprints the paths of their symbols. The sheets,
# the project file, the library table and the library footprint keep their bytes (SHA-256 without carriage returns)
$uq120e = Read-Json (Join-Path $Out "ui_script_kicad_eco.json")
$q120eDir = Join-Path $Out "sample_kicad_eco"
$q120e = [System.IO.File]::ReadAllText((Join-Path $q120eDir "demo.kicad_pcb")).Replace("`r", "")
$q120eWant = [ordered]@{ "demo.kicad_pro" = "3e1477ed63129b0b3b93e6e5f6f297863fbf7f3f9a361b2ada28be73223f5098"; "demo.kicad_sch" = "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707"; "load.kicad_sch" = "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"; "fp-lib-table" = "bfd4449da6584b774363513bdcf7ad349e16a03569e22ca35c1b67dc53287982"; "syn.pretty/R_0603.kicad_mod" = "38392476fe930bbbf914b06509b40f77c5522173ae84424d760603b06f899b54" }
$kicadEcoUntouched = @()
foreach ($q120en in $q120eWant.Keys) {
  $q120et = [System.IO.File]::ReadAllText((Join-Path $q120eDir $q120en)).Replace("`r", "")
  $q120eh = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q120et)))).Replace("-", "").ToLower()
  $kicadEcoUntouched += ($q120eh -eq $q120eWant[$q120en])
}
$q120eRefs = @("R1", "R2", "R3", "R4" | Where-Object { (Q94-Count $q120e ('(fp_text reference "' + $_ + '"')) -eq 1 }).Count
$kicadEco = @(
  $q120e.StartsWith('(kicad_pcb (version 20221018) (generator pcbnew)'),
  (((Q94-Count $q120e '(footprint "syn:R_0603"') -eq 4) -and ((Q94-Count $q120e '(footprint ') -eq 4)),
  ((-not $q120e.Contains('syn:Slot')) -and (-not $q120e.Contains('syn:PinHeader_1x02'))),
  ((Q94-Count $q120e '(path "/') -eq 4),
  ((-not $q120e.Contains('REF**')) -and ($q120eRefs -eq 4)),
  ((Q94-Count $q120e '(descr "Resistor 0603")') -eq 2),
  (((Q94-Count $q120e '(segment ') -eq 6) -and ((Q94-Count $q120e '(via ') -eq 1) -and ((Q94-Count $q120e '(zone ') -eq 1)),
  (((Q94-Count $q120e '(roundrect_rratio 0.25) (net 3 "/VOUT") (tstamp ') -eq 2) -and ((Q94-Count $q120e '(roundrect_rratio 0.25) (net 1 "GND") (tstamp ') -eq 2)),
  ($q120e.Contains('    (path "/20000000-0000-4000-8000-000000000103")' + "`n") -and $q120e.Contains('    (path "/10000000-0000-4000-8000-0000000000aa/20000000-0000-4000-8000-000000000304")' + "`n"))
)
$q120eOk = ($uq120e.ok -eq $true) -and ($uq120e.steps_done -eq $uq120e.steps_total) -and (@($kicadEco | Where-Object { $_ -ne $true }).Count -eq 0) -and ($kicadEco.Count -eq 9) -and (@($kicadEcoUntouched | Where-Object { $_ -ne $true }).Count -eq 0) -and ($kicadEcoUntouched.Count -eq 5)
$sheetsOk = $sheetsOk -and $q120eOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q120eOk'
Write-Host "Q-120 kicad_eco $($uq120e.ok) $($uq120e.steps_done)/$($uq120e.steps_total) saved board $kicadEco files untouched $kicadEcoUntouched"
# QUEUE Q-094 phase 5, new symbols (kicad_paste, the same sample in its own folder): R3 of the root sheet copied with
# Ctrl+C and pasted with Ctrl+V 12.7 mm to its right, then Ctrl+S - the saved demo.kicad_sch keeps its format line and
# holds a fourth resistor list at the new place: a copy of a list of the file (its dialect, the fields of R3), R3 itself
# where it was; the reference R3 is there twice (the user letters the copy), three uuids are new (the symbol and its
# two pins); the file is longer by exactly the lines of one resistor list; the child sheet keeps its bytes
$uq94v = Read-Json (Join-Path $Out "ui_script_kicad_paste.json")
$q94vDir = Join-Path $Out "sample_kicad_paste"
$q94vRoot = [System.IO.File]::ReadAllText((Join-Path $q94vDir "demo.kicad_sch")).Replace("`r", "")
$q94vLoad = [System.IO.File]::ReadAllText((Join-Path $q94vDir "load.kicad_sch")).Replace("`r", "")
$q94vHash = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94vLoad)))).Replace("-", "").ToLower()
$q94vUuids = @([regex]::Matches($q94vRoot, '\(uuid ([0-9a-f-]+)\)') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique).Count
$kicadPasted = @(
  $q94vRoot.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  ((Q94-Count $q94vRoot '(symbol (lib_id "syn:R")') -eq 4),
  $q94vRoot.Contains('(symbol (lib_id "syn:R") (at 127 72.39 0) (unit 1)'),
  $q94vRoot.Contains('(symbol (lib_id "syn:R") (at 114.3 72.39 0) (unit 1)'),
  ((Q94-Count $q94vRoot '(property "Reference" "R3"') -eq 2),
  ((Q94-Count $q94vRoot '(reference "R3") (unit 1)') -eq 2),
  ($q94vUuids -eq 28),
  ((Q94-Count $q94vRoot "`n") -eq 288),
  ($q94vHash -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47")
)
$q094vOk = ($uq94v.ok -eq $true) -and ($uq94v.steps_done -eq $uq94v.steps_total) -and (@($kicadPasted | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094vOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094vOk'
Write-Host "Q-094 kicad_paste $($uq94v.ok) $($uq94v.steps_done)/$($uq94v.steps_total) saved sheet $kicadPasted"
# QUEUE Q-120, Place > Part on a KiCad sheet (kicad_place, the same sample in its own folder with a symbol library
# `parts` named by the project's sym-lib-table): LED_RED (a derived symbol of the library), syn:R (a symbol the sheet
# embeds) and VBUS (a power symbol of the library) placed through the Place Part window, then Ctrl+S - the saved
# demo.kicad_sch keeps its format line and holds the three new symbol lists at the clicked places (unlettered: D?, R?;
# the power symbol numbered behind the sheet's last one), the two library symbols it did not hold embedded once each
# (the derived one written out whole: no `extends`), eight new uuids (three symbols, five pins) and exactly the lines
# of those five lists more; the child sheet and the library file keep their bytes
$uq120p = Read-Json (Join-Path $Out "ui_script_kicad_place.json")
$q120pDir = Join-Path $Out "sample_kicad_place"
$q120pRoot = [System.IO.File]::ReadAllText((Join-Path $q120pDir "demo.kicad_sch")).Replace("`r", "")
$q120pLoad = Q94f-Hash ([System.IO.File]::ReadAllText((Join-Path $q120pDir "load.kicad_sch")).Replace("`r", ""))
$q120pLib = Q94f-Hash ([System.IO.File]::ReadAllText((Join-Path $q120pDir "parts.kicad_sym")).Replace("`r", ""))
$q120pUuids = @([regex]::Matches($q120pRoot, '\(uuid ([0-9a-f-]+)\)') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique).Count
$kicadPlaced = @(
  $q120pRoot.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  $q120pRoot.Contains('(symbol (lib_id "parts:LED_RED") (at 127 72.39 0) (unit 1)'),
  $q120pRoot.Contains('(symbol (lib_id "syn:R") (at 139.7 72.39 0) (unit 1)'),
  $q120pRoot.Contains('(symbol (lib_id "parts:VBUS") (at 127 83.82 0) (unit 1)'),
  ((Q94-Count $q120pRoot '(symbol (lib_id "syn:R")') -eq 4),
  (((Q94-Count $q120pRoot '(symbol "parts:LED_RED"') -eq 1) -and ((Q94-Count $q120pRoot '(symbol "LED_RED_1_1"') -eq 1) -and ((Q94-Count $q120pRoot '(symbol "parts:VBUS"') -eq 1)),
  ((Q94-Count $q120pRoot 'extends') -eq 0),
  (((Q94-Count $q120pRoot '(reference "D?") (unit 1)') -eq 1) -and ((Q94-Count $q120pRoot '(reference "R?") (unit 1)') -eq 1) -and ((Q94-Count $q120pRoot '(reference "#PWR02") (unit 1)') -eq 1)),
  ($q120pUuids -eq 33),
  ((Q94-Count $q120pRoot "`n") -eq 417),
  ($q120pLoad -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47"),
  ($q120pLib -eq "77728e64dd6013e3b9a1c245a3cc9860085ef1147d24594acf858a71cce7ec71")
)
$q120pOk = ($uq120p.ok -eq $true) -and ($uq120p.steps_done -eq $uq120p.steps_total) -and (@($kicadPlaced | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q120pOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q120pOk'
Write-Host "Q-120 kicad_place $($uq120p.ok) $($uq120p.steps_done)/$($uq120p.steps_total) saved sheet $kicadPlaced"
# QUEUE Q-120 part 2, Place > Sheet Entry on a sheet of the reference format (entry_place, the sample in its own
# folder): Entry1 anchored on the right edge of the sheet symbol (500 mil below its top), a click away from the symbol
# placed nothing, Entry2 on the left edge (700 mil) after Tab / Resume - the saved Top.SchDoc holds exactly two more
# entry records, each with the key set and key order of the reference files' entries (Side only when not left, no
# IOType for Unspecified, no IndexInSheet); the sample's own two entries keep their records
$uq120e = Read-Json (Join-Path $Out "ui_script_entry_place.json")
$q120eText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_entry_place") "Top.SchDoc")))
$q120eRecs = @([regex]::Matches($q120eText, "\|RECORD=16[^\x00]*") | ForEach-Object { $_.Value })
$q120eTail = '\|Color=128\|AreaColor=8454143\|TextColor=128\|TextFontID=1\|TextStyle=Full\|Name={0}\|UniqueID=[A-Z]{{8}}\|ArrowKind=Block & Triangle$'
$q120eOne = '^\|RECORD=16\|OwnerIndex=1\|OwnerPartId=-1\|Side=1\|DistanceFromTop=5' + ($q120eTail -f 'Entry1')
$q120eTwo = '^\|RECORD=16\|OwnerIndex=1\|OwnerPartId=-1\|DistanceFromTop=7' + ($q120eTail -f 'Entry2')
$entryPlaced = @(
  ($q120eRecs.Count -eq 4),
  (@($q120eRecs | Where-Object { $_ -cmatch $q120eOne }).Count -eq 1),
  (@($q120eRecs | Where-Object { $_ -cmatch $q120eTwo }).Count -eq 1),
  ($q120eRecs -ccontains '|RECORD=16|OwnerIndex=1|Side=0|DistanceFromTop=8|Name=IN_POS|IOType=1|Color=128|AreaColor=8454143|TextColor=128'),
  ($q120eRecs -ccontains '|RECORD=16|OwnerIndex=1|Side=1|DistanceFromTop=2|Name=LIN_TX|IOType=2|Color=128|AreaColor=8454143|TextColor=128')
)
$q120eOk = ($uq120e.ok -eq $true) -and ($uq120e.steps_done -eq $uq120e.steps_total) -and (@($entryPlaced | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q120eOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q120eOk'
Write-Host "Q-120 entry_place $($uq120e.ok) $($uq120e.steps_done)/$($uq120e.steps_total) saved records $entryPlaced"
# QUEUE Q-120 part 2, Place > Sheet Entry on a KiCad sheet (kicad_entry, the KiCad sample in its own folder): a pin
# on the top edge, the right edge and (after Tab / Resume) the bottom edge of the sheet symbol Load, then Ctrl+S - the
# saved demo.kicad_sch keeps its format line and holds three more pin lists in the sheet symbol (the angle is the
# side: 90 top, 0 right, 270 bottom; unspecified = passive), each with its own uuid, the file's own pin IN once, and
# exactly the twelve lines of those lists more; the child sheet keeps its bytes
$uq120k = Read-Json (Join-Path $Out "ui_script_kicad_entry.json")
$q120kDir = Join-Path $Out "sample_kicad_entry"
$q120kRoot = [System.IO.File]::ReadAllText((Join-Path $q120kDir "demo.kicad_sch")).Replace("`r", "")
$q120kLoad = Q94f-Hash ([System.IO.File]::ReadAllText((Join-Path $q120kDir "load.kicad_sch")).Replace("`r", ""))
$q120kUuids = @([regex]::Matches($q120kRoot, '\(uuid ([0-9a-f-]+)\)') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique).Count
$q120kPins = [regex]::Matches($q120kRoot, '\(pin "[A-Za-z0-9]+" (?:input|passive) \(at ').Count
$kicadEntries = @(
  $q120kRoot.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  $q120kRoot.Contains("(pin `"Entry1`" passive (at 167.64 50.8 90)`n      (effects (font (size 1.27 1.27)) (justify right))"),
  $q120kRoot.Contains("(pin `"Entry2`" passive (at 177.8 60.96 0)`n      (effects (font (size 1.27 1.27)) (justify right))"),
  $q120kRoot.Contains("(pin `"Entry3`" passive (at 165.1 66.04 270)`n      (effects (font (size 1.27 1.27)) (justify left))"),
  (((Q94-Count $q120kRoot '(pin "IN" input (at 152.4 58.42 180)') -eq 1) -and ($q120kPins -eq 4)),
  ($q120kUuids -eq 28),
  ((Q94-Count $q120kRoot "`n") -eq 274),
  ($q120kLoad -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47")
)
$q120kOk = ($uq120k.ok -eq $true) -and ($uq120k.steps_done -eq $uq120k.steps_total) -and (@($kicadEntries | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q120kOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q120kOk'
Write-Host "Q-120 kicad_entry $($uq120k.ok) $($uq120k.steps_done)/$($uq120k.steps_total) saved sheet $kicadEntries"
# QUEUE Q-094 phase 7, a sheet file used several times (kicad_inst, a sample of its own: the child sheet load.kicad_sch
# is placed twice): the second placement shown, its reference R5 set to R9, Ctrl+S - the saved load.kicad_sch is the
# original with ONE changed line, the (reference ...) of the second placement (the symbol's own property and the first
# placement keep R4). Then the pin IN of the sheet symbol Load on the root sheet is dragged two grid steps down its
# side and saved: its (pin ...) list holds the new point, the pin of the other sheet symbol is where it was, the wire
# still ends on the moved pin (two new pieces = eight more lines)
$uq94i = Read-Json (Join-Path $Out "ui_script_kicad_inst.json")
$q94iDir = Join-Path $Out "sample_kicad_inst"
$q94iRoot = [System.IO.File]::ReadAllText((Join-Path $q94iDir "demo.kicad_sch")).Replace("`r", "")
$q94iLoad = [System.IO.File]::ReadAllText((Join-Path $q94iDir "load.kicad_sch")).Replace("`r", "")
$q94iLoadHash = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94iLoad)))).Replace("-", "").ToLower()
$kicadPlaced = @(
  ((Q94-Count $q94iLoad '(reference "R9") (unit 1)') -eq 1),
  ((Q94-Count $q94iLoad '(reference "R4") (unit 1)') -eq 1),
  ((Q94-Count $q94iLoad '"R5"') -eq 0),
  $q94iLoad.Contains('(property "Reference" "R4" (at 104.14'),
  ($q94iLoadHash -eq "d5c1027e7cfd067c0c9ccbf9e9edaed475ce8951300a39dce180802b6f541576"),
  ((Q94-Count $q94iRoot '(pin "IN" input (at 152.4 60.96 180)') -eq 1),
  ((Q94-Count $q94iRoot '(pin "IN" input (at 152.4 83.82 180)') -eq 1),
  $q94iRoot.Contains('(wire (pts (xy 146.05 60.96) (xy 152.4 60.96))'),
  $q94iRoot.Contains('(wire (pts (xy 139.7 58.42) (xy 146.05 58.42))'),
  ((Q94-Count $q94iRoot "`n") -eq 299)
)
$q094iOk = ($uq94i.ok -eq $true) -and ($uq94i.steps_done -eq $uq94i.steps_total) -and (@($kicadPlaced | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094iOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094iOk'
Write-Host "Q-094 kicad_inst $($uq94i.ok) $($uq94i.steps_done)/$($uq94i.steps_total) saved sheet $kicadPlaced"
# QUEUE Q-094, Save Copy As + auto save + Recover on a KiCad project (autosave_kicad, then autosave_kicad_recover; the
# same sample in its own folder): R3 dragged 12.7 mm right; copy.kicad_sch (File > Save Copy As) keeps the format line
# and holds R3 at its new place; after the kill and Recover > Restore demo.kicad_sch holds the same text as the copy
# (the wire pieces the drag added get their uuids per writing, so uuids are masked for this comparison), the file it
# replaced is kept unchanged as the backup (= the sheet as it was before the edit), no recovery copy is left and the
# child sheet keeps its bytes
$uq94c = Read-Json (Join-Path $Out "ui_script_autosave_kicad.json")
$uq94r = Read-Json (Join-Path $Out "ui_script_autosave_kicad_recover.json")
$q94cDir = Join-Path $Out "sample_kicad_copy"
function Q94-Text([string]$Path) { if (Test-Path -LiteralPath $Path) { return [System.IO.File]::ReadAllText($Path).Replace("`r", "") } else { return "" } }
function Q94-Hash([string]$Text) { return ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($Text)))).Replace("-", "").ToLower() }
function Q94-NoUuid([string]$Text) { return [regex]::Replace($Text, '\(uuid [0-9a-f-]+\)', '(uuid U)') }
$q94cCopy = Q94-Text (Join-Path $q94cDir "copy.kicad_sch")
$q94cRec = Join-Path $q94cDir ".tracetium-recovery"
$kicadCopied = @(
  $q94cCopy.StartsWith('(kicad_sch (version 20230121) (generator eeschema)'),
  $q94cCopy.Contains('(symbol (lib_id "syn:R") (at 127 72.39 0) (unit 1)'),
  (-not $q94cCopy.Contains('(symbol (lib_id "syn:R") (at 114.3 72.39 0) (unit 1)')),
  ((Q94-Count $q94cCopy '(symbol (lib_id "syn:R")') -eq 3),
  ((Q94-NoUuid (Q94-Text (Join-Path $q94cDir "demo.kicad_sch"))) -ceq (Q94-NoUuid $q94cCopy)),
  ((Q94-Hash (Q94-Text (Join-Path $q94cRec "demo.kicad_sch.before-restore"))) -eq "0c17bdc99e6f479818be71b48895d2be9962fda09c7ec19c4c489de31cd8e707"),
  (-not (Test-Path -LiteralPath (Join-Path $q94cRec "demo.kicad_sch"))),
  ((Q94-Hash (Q94-Text (Join-Path $q94cDir "load.kicad_sch"))) -eq "7eb57632dba0cbd1a4aeacc9011840a8a540a088b350cc1563c19141bb115a47")
)
$q094cOk = ($uq94c.ok -eq $true) -and ($uq94c.steps_done -eq $uq94c.steps_total) -and ($uq94r.ok -eq $true) -and ($uq94r.steps_done -eq $uq94r.steps_total) -and (@($kicadCopied | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q094cOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094cOk'
Write-Host "Q-094 autosave_kicad $($uq94c.ok) $($uq94c.steps_done)/$($uq94c.steps_total) recover $($uq94r.ok) $($uq94r.steps_done)/$($uq94r.steps_total) copy, restored sheet, backup $kicadCopied"
# QUEUE Q-094 phase 4 (kicad_open, a small KiCad project in its own folder): the project file opens by path with its
# root sheet, the rows of its two library tables and its rule file in the Projects panel; a sheet without a project
# file opens alone; a board of format 20171130 says which release wrote it; Recent Projects lists what was opened.
# solo.kicad_sch has the other program's lock file beside it: the script sees the notice and a refused Ctrl+S.
# Opening writes nothing and neither does the refused save: every fixture file (the lock file too) keeps its bytes
# (SHA-256 of the text without carriage returns) and no file with a KiCad name was added to the folder
$uq94o = Read-Json (Join-Path $Out "ui_script_kicad_open.json")
$q94oDir = Join-Path $Out "sample_kicad_open"
$q94oWant = [ordered]@{ "fp-lib-table" = "8aba4a1b92518013c350034050c1d6ec5fa29dcab9b4a59207488d7ad67c6b2e"; "old.kicad_pcb" = "5ee733e14a4d2a4f0d515041c41d02b2ba71d6202178077cbac0886c9c7f0cab"; "open.kicad_dru" = "fa327833932a6ff8eeec5b0500e818d96d90bf9c63f716645d2171402cffa726"; "open.kicad_pro" = "b10880daad4c6bd0b488d3ae917cab3cb97c6fd1875516c89176046bfd4ef345"; "open.kicad_sch" = "4daa72f0135b04f049fb9553375a652840de928f8b4a7497abac480c73fd527f"; "parts.kicad_sym" = "4db5a10b54fc8ddd3f23e03bc18026da4eb9b777fab1ee28fc6bc6d009c8f97d"; "solo.kicad_sch" = "e9ad1f0314d62cb5c3992427757934e611d4c3b820f4a02018fb6fe97d9e345d"; "sym-lib-table" = "cbe1e8e9cf7fdb6eed04b3dfb6070bf2bb4c510ba919a79373acb7f9977707f7"; "~solo.kicad_sch.lck" = "42c6308a73de44dae5106ed70a76b8620e42351d8b3e96ece7798c6becf10668" }
$kicadOpenUntouched = @()
foreach ($q94on in $q94oWant.Keys) {
  $q94ot = [System.IO.File]::ReadAllText((Join-Path $q94oDir $q94on)).Replace("`r", "")
  $q94oh = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94ot)))).Replace("-", "").ToLower()
  $kicadOpenUntouched += ($q94oh -eq $q94oWant[$q94on])
}
$kicadOpenFiles = @(Get-ChildItem -Path $q94oDir -File | Where-Object { ($_.Name -like "*kicad*") -or ($_.Name -like "*lib-table*") } | ForEach-Object { $_.Name } | Sort-Object)
$q094oOk = ($uq94o.ok -eq $true) -and ($uq94o.steps_done -eq $uq94o.steps_total) -and (@($kicadOpenUntouched | Where-Object { $_ -ne $true }).Count -eq 0) -and ($kicadOpenUntouched.Count -eq 9) -and (($kicadOpenFiles -join ",") -eq (@($q94oWant.Keys | Sort-Object) -join ","))
$sheetsOk = $sheetsOk -and $q094oOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094oOk'
Write-Host "Q-094 kicad_open $($uq94o.ok) $($uq94o.steps_done)/$($uq94o.steps_total) files untouched $kicadOpenUntouched $kicadOpenFiles"
# QUEUE Q-094 phase 8 (kicad_rules, a KiCad project with a board in its own folder): Design > Rules... lists the rules made from the project file's net classes and board constraints; a new rule is not applied (the project file has no
# place for it); the clearance and the track width of class pwr set to 0.7 mm are written by File > Save into the project file as two value spans. The board file keeps its bytes and the project file is the original with exactly
# those two numbers changed (SHA-256 of the text without carriage returns; the saved project file was given to the other program's command-line check as a black box - its result is in crates/tr-io-kicad/tests/it/rules_write.rs);
# no file with a KiCad name was added to the folder
$uq94u = Read-Json (Join-Path $Out "ui_script_kicad_rules.json")
$q94uDir = Join-Path $Out "sample_kicad_rules"
$q94uWant = [ordered]@{ "demo.kicad_pcb" = "28c53cf7f2f43a76ab49549c9e053c467e44c5662e52720e254827e12f55eddb"; "demo.kicad_pro" = "32ca5579d074c3ea0aef4652785f4ab81c1b14471052e63bb01b9adbc20413f9" }
$kicadRulesUntouched = @()
foreach ($q94un in $q94uWant.Keys) {
  $q94ut = [System.IO.File]::ReadAllText((Join-Path $q94uDir $q94un)).Replace("`r", "")
  $q94uh = ([System.BitConverter]::ToString($q94Sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($q94ut)))).Replace("-", "").ToLower()
  $kicadRulesUntouched += ($q94uh -eq $q94uWant[$q94un])
}
$kicadRulesFiles = @(Get-ChildItem -Path $q94uDir -File | Where-Object { $_.Name -like "*kicad*" } | ForEach-Object { $_.Name } | Sort-Object)
$q094uOk = ($uq94u.ok -eq $true) -and ($uq94u.steps_done -eq $uq94u.steps_total) -and (@($kicadRulesUntouched | Where-Object { $_ -ne $true }).Count -eq 0) -and ($kicadRulesUntouched.Count -eq 2) -and (($kicadRulesFiles -join ",") -eq (@($q94uWant.Keys | Sort-Object) -join ","))
$sheetsOk = $sheetsOk -and $q094uOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q094uOk'
Write-Host "Q-094 kicad_rules $($uq94u.ok) $($uq94u.steps_done)/$($uq94u.steps_total) files as expected $kicadRulesUntouched $kicadRulesFiles"
# QUEUE Q-044: ecosync - Design > Update PCB Document through the Engineering Change Order window; the saved board has
# R2 (footprint R0603 of Sample.PcbLib, a new Components6 record) linked to the part placed on Child.SchDoc next to
# the sample's own R1 (two different unique ids under the sheet symbol's), and the saved sheet has the second RES
$uq44 = Read-Json (Join-Path $Out "ui_script_ecosync.json")
$sampleEco = Join-Path $Out "sample_ecosync"
$ecoText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleEco "Demo.PcbDoc")))
$ecoSch = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleEco "Child.SchDoc")))
$ecoR2 = ([regex]::Matches($ecoText, [regex]::Escape("|SOURCEDESIGNATOR=R2|"))).Count
$ecoLinks = @([regex]::Matches($ecoText, "\|SOURCEUNIQUEID=\\CHILDSHT\\([A-Z]{8})\|") | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique).Count
$ecoLib = ([regex]::Matches($ecoText, [regex]::Escape("|SOURCEFOOTPRINTLIBRARY=Sample.PcbLib|"))).Count
$ecoFp = ([regex]::Matches($ecoText, [regex]::Escape("|PATTERN=R0603|"))).Count
$ecoRes = ([regex]::Matches($ecoSch, [regex]::Escape("|LibReference=RES|"))).Count
$ecosyncOk = ($ecoR2 -eq 1) -and ($ecoLinks -eq 2) -and ($ecoLib -eq 1) -and ($ecoFp -eq 2) -and ($ecoRes -eq 2) -and $ecoSch.Contains("|Text=R2|")
$q044Ok = $ecosyncOk -and ($uq44.ok -eq $true) -and ($uq44.steps_done -eq $uq44.steps_total)
$sheetsOk = $sheetsOk -and $q044Ok; Note-Sheets 'install_test.ps1:2066 $sheetsOk = $sheetsOk -and $q044Ok'
Write-Host "Q-044 ecosync $ecosyncOk"
# econetnames - Update PCB with SIG taking the name GND gives up: the saved board has VSS and GND once each, no SIG
$uenn = Read-Json (Join-Path $Out "ui_script_econetnames.json")
$ennText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_econetnames") "Demo.PcbDoc")))
$econetnamesOk = (([regex]::Matches($ennText, "\|NAME=VSS(?=[|\x00])")).Count -eq 1) -and (([regex]::Matches($ennText, "\|NAME=GND(?=[|\x00])")).Count -eq 1) -and (([regex]::Matches($ennText, "\|NAME=SIG(?=[|\x00])")).Count -eq 0)
$sheetsOk = $sheetsOk -and ($uenn.ok -eq $true) -and ($uenn.steps_done -eq $uenn.steps_total) -and $econetnamesOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and econetnames'
Write-Host "econetnames $econetnamesOk"
# QUEUE Q-211: ecolong - the ecosync sequence in a project folder with a long name; Report Changes... wrote the report
# (its long path in the window's info line) and Close still closed the window: every step done, the report exists and
# the saved board has R2 as in ecosync
$uq211 = Read-Json (Join-Path $Out "ui_script_ecolong.json")
$sampleLong = Join-Path $Out "sample_ecolong_long-project-folder-long-project-folder-long-project-folder-long-project-folder-long-project-folder-"
$longReport = Test-Path -LiteralPath (Join-Path (Join-Path $sampleLong "Project Outputs for Demo") "Change Order Report - Demo.html")
$longText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleLong "Demo.PcbDoc")))
$longR2 = ([regex]::Matches($longText, [regex]::Escape("|SOURCEDESIGNATOR=R2|"))).Count
$q211Ok = $longReport -and ($longR2 -eq 1) -and ($uq211.ok -eq $true) -and ($uq211.steps_done -eq $uq211.steps_total)
$sheetsOk = $sheetsOk -and $q211Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q211Ok'
Write-Host "Q-211 ecolong report=$longReport R2=$longR2 $($uq211.steps_done)/$($uq211.steps_total)"
# QUEUE Q-212: draftclose - Properties values typed but not confirmed: Ctrl+S saved Comment 47k, Ctrl+F4 > Save saved
# Designator R9, the refused half-typed Location X left X at 3000 mil (Location.X=300), and the half-typed 33k of the
# cancelled File > Exit was not saved (the scripted run ends without the question)
$uq212 = Read-Json (Join-Path $Out "ui_script_draftclose.json")
$dcText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_draftclose") "Child.SchDoc")))
$dcComment = @([regex]::Matches($dcText, '\|RECORD=41\|[^\x00]*') | Where-Object { ($_.Value + '|') -match '\|Name=Comment\|' -and ($_.Value + '|') -match '\|Text=47k\|' }).Count -ge 1
$dcDes = $dcText -match '\|RECORD=34\|([^\x00]*\|)?Text=R9\|'
$dcX = $dcText -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=300\|'
$dcNo33 = -not ($dcText -match '\|Text=33k\|')
$q212Ok = $dcComment -and $dcDes -and $dcX -and $dcNo33 -and ($uq212.ok -eq $true) -and ($uq212.steps_done -eq $uq212.steps_total)
$sheetsOk = $sheetsOk -and $q212Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q212Ok'
Write-Host "Q-212 draftclose comment=$dcComment des=$dcDes x=$dcX no33=$dcNo33 $($uq212.steps_done)/$($uq212.steps_total)"
# QUEUE Q-341: schclip - reset on, R1 copied With Reference (handle = its origin), Ctrl+V at (4500, 1000) mil, Undo /
# Redo, Save, Close Project, reopen: one component more than the fresh sample, one R1 (still at 300/300), one R?, the
# copy at 450/100 with a fresh UniqueID
$uq341 = Read-Json (Join-Path $Out "ui_script_schclip.json")
$scRecs = { param($d) @([regex]::Matches([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out $d) "Child.SchDoc"))), '\|RECORD=(?:1|34)\|[^\x00]*') | ForEach-Object { $_.Value + '|' }) }
$scClip = & $scRecs "sample_schclip"; $scFresh = & $scRecs "sample_fresh"
$scCm = @($scClip | Where-Object { $_.StartsWith('|RECORD=1|') }); $sfCm = @($scFresh | Where-Object { $_.StartsWith('|RECORD=1|') })
$scUid = { param($x) if ($x -match '\|UniqueID=([^|]*)\|') { $Matches[1] } else { $null } }
$scNew = @($scCm | Where-Object { $_.Contains('|Location.X=450|') -and $_.Contains('|Location.Y=100|') })
$scCount = $scCm.Count -eq ($sfCm.Count + 1)
$scR1 = @($scClip | Where-Object { $_.StartsWith('|RECORD=34|') -and $_.Contains('|Text=R1|') }).Count -eq 1
$scRq = @($scClip | Where-Object { $_.StartsWith('|RECORD=34|') -and $_.Contains('|Text=R?|') }).Count -eq 1
$scOrig = @($scCm | Where-Object { $_.Contains('|Location.X=300|') -and $_.Contains('|Location.Y=300|') }).Count -ge 1
$scFreshIds = @($sfCm | ForEach-Object { & $scUid $_ })
$scId = ($scNew.Count -eq 1) -and [bool](& $scUid $scNew[0]) -and -not ($scFreshIds -contains (& $scUid $scNew[0]))
$q341Ok = $scCount -and $scR1 -and $scRq -and $scOrig -and $scId -and ($uq341.ok -eq $true) -and ($uq341.steps_done -eq $uq341.steps_total)
$sheetsOk = $sheetsOk -and $q341Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q341Ok'
Write-Host "Q-341 schclip count=$scCount r1=$scR1 rq=$scRq orig=$scOrig id=$scId $($uq341.steps_done)/$($uq341.steps_total)"
# QUEUE Q-342: pinplace - Place › Pin with Designator Increment 2, Name D7, Name Increment -1, X, Alt axis, Ctrl+S: the
# saved Sample.SchLib holds each new pin once (Name and Designator as length-prefixed strings, like $pinOk)
$uq342 = Read-Json (Join-Path $Out "ui_script_pinplace.json")
$ppText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_pinplace") "Sample.SchLib")))
$ppCount = { param($n, $d) ([regex]::Matches($ppText, [regex]::Escape([string][char]2 + $n + [char]1 + $d))).Count }
$ppSaved = @((& $ppCount "D7" "3"), (& $ppCount "D6" "5"), (& $ppCount "D5" "7"))
$q342Ok = ($ppSaved -join ",") -eq "1,1,1" -and ($uq342.ok -eq $true) -and ($uq342.steps_done -eq $uq342.steps_total)
$sheetsOk = $sheetsOk -and $q342Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q342Ok'
Write-Host "Q-342 pinplace saved=$($ppSaved -join ',') $($uq342.steps_done)/$($uq342.steps_total)"
# QUEUE Q-343: recentdocs - Child.SchDoc closed and reopened from File > Recent Documents, then removed in File > All
# Recent Documents and Projects...: recentdocs_cfg\recent_documents.txt exists without Child.SchDoc, recent_projects.txt
# still names Demo.PrjPcb first
$uq343 = Read-Json (Join-Path $Out "ui_script_recentdocs.json")
$rdDir = Join-Path $Out "recentdocs_cfg"
$rdFile = Join-Path $rdDir "recent_documents.txt"
$rpFile = Join-Path $rdDir "recent_projects.txt"
$rdGone = (Test-Path $rdFile) -and -not (@(Get-Content -Encoding UTF8 $rdFile) | Where-Object { $_ -like "*Child.SchDoc*" })
$rpLines = @(if (Test-Path $rpFile) { Get-Content -Encoding UTF8 $rpFile | Where-Object { $_.Trim() -ne "" } })
$rpFirst = ($rpLines.Count -gt 0) -and $rpLines[0].Trim().EndsWith("Demo.PrjPcb")
$rd0 = @($rdGone, $rpFirst)
$q343Ok = $rdGone -and $rpFirst -and ($uq343.ok -eq $true) -and ($uq343.steps_done -eq $uq343.steps_total)
$sheetsOk = $sheetsOk -and $q343Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q343Ok'
Write-Host "Q-343 recentdocs $q343Ok $($rd0 -join ' | ') $($uq343.steps_done)/$($uq343.steps_total)"
# QUEUE Q-353: newtmpl - Create Templates Folder made newtmpl_docs\Tracetium\Templates, the app made the template Starter
# there (Starter.PrjPcb + Sheet1.SchDoc) and from it sample_newtmpl\Gamma\Gamma.PrjPcb ([Design], OutputPath for Gamma,
# the sheet listed) + Gamma\Sheet1.SchDoc; the Description "first board" is in no file (session only, D3 b)
$uq353 = Read-Json (Join-Path $Out "ui_script_newtmpl.json")
$ntLatin = [System.Text.Encoding]::GetEncoding(28591)
$ntG = Join-Path (Join-Path $Out "sample_newtmpl") "Gamma"
$ntPf = Join-Path $ntG "Gamma.PrjPcb"
$ntP = if (Test-Path $ntPf) { $ntLatin.GetString([System.IO.File]::ReadAllBytes($ntPf)) } else { "" }
$ntT = Join-Path $Out "newtmpl_docs\Tracetium\Templates\Starter"
$ntAll = (@(Get-ChildItem -Recurse -File -Path $ntG, $ntT -ErrorAction SilentlyContinue) | ForEach-Object { $ntLatin.GetString([System.IO.File]::ReadAllBytes($_.FullName)) }) -join ""
$nt0 = @($ntP.StartsWith("[Design]`r`n"), $ntP.Contains("OutputPath=Project Outputs for Gamma`r`n"), $ntP.Contains("DocumentPath=Sheet1.SchDoc`r`n[Configuration1]`r`n"), (Test-Path (Join-Path $ntG "Sheet1.SchDoc")), (Test-Path (Join-Path $ntT "Starter.PrjPcb")), (-not $ntAll.Contains("first board")))
$q353Ok = (@($nt0 | Where-Object { -not $_ }).Count -eq 0) -and ($uq353.ok -eq $true) -and ($uq353.steps_done -eq $uq353.steps_total)
$sheetsOk = $sheetsOk -and $q353Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q353Ok'
Write-Host "Q-353 newtmpl $q353Ok $($nt0 -join ',') $($uq353.steps_done)/$($uq353.steps_total)"
# QUEUE Q-354 step 4: addnewlib - Add New to Project > Schematic Library / PCB Library saved Schlib1.SchLib (Component_1)
# and PcbLib1.PcbLib (PCBComponent_1 and the drawn TESTPOINT) beside Demo.PrjPcb, both listed in it; kicadaddnew - Add New > Schematic on the KiCad
# project wrote Sheet1.kicad_sch and the root demo.kicad_sch names it in its new sheet symbol
$uq354l = Read-Json (Join-Path $Out "ui_script_addnewlib.json")
$uq354k = Read-Json (Join-Path $Out "ui_script_kicadaddnew.json")
function Read-Q354([string]$Dir, [string]$Name) { $f = Join-Path (Join-Path $Out $Dir) $Name; if (Test-Path $f) { , [System.IO.File]::ReadAllBytes($f) } else { , [byte[]]::new(0) } }
function Test-Q354([byte[]]$B, [string]$Name) { ([System.Text.Encoding]::GetEncoding(28591).GetString($B).Contains($Name)) -or ([System.Text.Encoding]::Unicode.GetString($B).Contains($Name)) -or (($B.Length -gt 1) -and [System.Text.Encoding]::Unicode.GetString($B, 1, $B.Length - 1).Contains($Name)) }
$anJ = $ntLatin.GetString((Read-Q354 "sample_addnewlib" "Demo.PrjPcb"))
$anK = $ntLatin.GetString((Read-Q354 "sample_kicadaddnew" "Sheet1.kicad_sch"))
$anR = $ntLatin.GetString((Read-Q354 "sample_kicadaddnew" "demo.kicad_sch"))
$an0 = @((Test-Q354 (Read-Q354 "sample_addnewlib" "Schlib1.SchLib") "Component_1"), (Test-Q354 (Read-Q354 "sample_addnewlib" "PcbLib1.PcbLib") "PCBComponent_1"), (Test-Q354 (Read-Q354 "sample_addnewlib" "PcbLib1.PcbLib") "TESTPOINT"), $anJ.Contains("DocumentPath=Schlib1.SchLib`r`n"), $anJ.Contains("DocumentPath=PcbLib1.PcbLib`r`n"), $anK.StartsWith("(kicad_sch"), $anR.Contains('"Sheet1.kicad_sch"'))
$q354Ok = (@($an0 | Where-Object { -not $_ }).Count -eq 0) -and ($uq354l.ok -eq $true) -and ($uq354l.steps_done -eq $uq354l.steps_total) -and ($uq354k.ok -eq $true) -and ($uq354k.steps_done -eq $uq354k.steps_total)
$sheetsOk = $sheetsOk -and $q354Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q354Ok'
Write-Host "Q-354 addnewlib/kicadaddnew $q354Ok $($an0 -join ',') $($uq354l.steps_done)/$($uq354l.steps_total) $($uq354k.steps_done)/$($uq354k.steps_total)"
# QUEUE Q-245: draftopen - a project dropped while a Properties value is typed but not confirmed: Save wrote Comment 47k
# into prj1, the refused half-typed Location X left X at 3000 mil (Location.X=300), the dropped project kept Comment 10k
$uq245 = Read-Json (Join-Path $Out "ui_script_draftopen.json")
$doText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_draftopen") "Child.SchDoc")))
$dxText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_draftopen_other") "Child.SchDoc")))
$doComment = @([regex]::Matches($doText, '\|RECORD=41\|[^\x00]*') | Where-Object { ($_.Value + '|') -match '\|Name=Comment\|' -and ($_.Value + '|') -match '\|Text=47k\|' }).Count -ge 1
$doX = $doText -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=300\|'
$dxComment = @([regex]::Matches($dxText, '\|RECORD=41\|[^\x00]*') | Where-Object { ($_.Value + '|') -match '\|Name=Comment\|' -and ($_.Value + '|') -match '\|Text=10k\|' }).Count -ge 1
$dxNo47 = -not ($dxText -match '\|Text=47k\|')
$q245Ok = $doComment -and $doX -and $dxComment -and $dxNo47 -and ($uq245.ok -eq $true) -and ($uq245.steps_done -eq $uq245.steps_total)
$sheetsOk = $sheetsOk -and $q245Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q245Ok'
Write-Host "Q-245 draftopen comment=$doComment x=$doX other10k=$dxComment otherNo47=$dxNo47 $($uq245.steps_done)/$($uq245.steps_total)"
# QUEUE Q-325: refusedvalue - a refused half-typed Location X (12.5m) changed nothing; the valid 2500mil + Enter + Ctrl+S
# saved Location.X=250 (was 300) and nothing else of R1's location; Q-327: the same ui-script then refuses 0.2xx in the
# Width of the free board track (note + Messages line, File › Save disabled), Q-328: then ".Designator" typed into the
# on-canvas F2 edit of a new board string is refused (note next to the string + Messages line) - all its steps count in steps_done == steps_total
$uq325 = Read-Json (Join-Path $Out "ui_script_refusedvalue.json")
$rvText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_refusedvalue") "Child.SchDoc")))
$rvX = $rvText -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=250\|'
$rvNo300 = -not ($rvText -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=300\|')
# Q-326: the switch through File › Recent Projects wrote nothing to the other sample - its R1 keeps Location.X=300
$rvoText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_refusedvalue_other") "Child.SchDoc")))
$rvOther300 = $rvoText -match '\|RECORD=1\|([^\x00]*\|)?Location\.X=300\|'
# a "|" typed into the Designator is refused: the saved record still says R1
$rvR1 = $rvText -match '\|RECORD=34\|([^\x00]*\|)?Text=R1\|'
$q325Ok = $rvX -and $rvNo300 -and $rvOther300 -and $rvR1 -and ($uq325.ok -eq $true) -and ($uq325.steps_done -eq $uq325.steps_total)
$sheetsOk = $sheetsOk -and $q325Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q325Ok'
Write-Host "Q-325 refusedvalue x250=$rvX no300=$rvNo300 other300=$rvOther300 r1=$rvR1 $($uq325.steps_done)/$($uq325.steps_total)"
# QUEUE Q-410: parammgr - Tools > Parameter Manager... wrote ONE new parameter (Accuracy = 5%, hidden, no lock) into the
# sheet that had no tab; the removed column left nothing, the Comment is as it was
$uq410 = Read-Json (Join-Path $Out "ui_script_parammgr.json")
$pmText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_parammgr") "Child.SchDoc")))
$pmAll = @([regex]::Matches($pmText, "\|RECORD=41\|[^\x00]*") | ForEach-Object { $_.Value + "|" })
$pmNew = @($pmAll | Where-Object { $_.Contains("|Name=Accuracy|") })
$pmGood = @($pmNew | Where-Object { $_.Contains("|Text=5%|") -and $_.Contains("|IsHidden=T|") -and -not $_.Contains("|ReadOnlyState=") }).Count
$pmLeft = @($pmAll | Where-Object { $_.Contains("|Name=Tolerance|") -or $_.Contains("|Name=Draft|") }).Count
$pmComment = @($pmAll | Where-Object { $_.Contains("|Name=Comment|") -and $_.Contains("|Text=10k|") }).Count
$q410Ok = ($pmNew.Count -eq 1) -and ($pmGood -eq 1) -and ($pmLeft -eq 0) -and ($pmComment -eq 1) -and ($uq410.ok -eq $true) -and ($uq410.steps_done -eq $uq410.steps_total)
$sheetsOk = $sheetsOk -and $q410Ok; Note-Sheets 'install_test.ps1 Q-410 q410Ok'
Write-Host "Q-410 parammgr new=$($pmNew.Count) good=$pmGood left=$pmLeft comment=$pmComment $($uq410.steps_done)/$($uq410.steps_total)"
# footprints - Properties of three selected parts gave them one footprint, a cell of the Parameter Manager changed the
# one of R3: two models R0805 and one R0603, each still the current PCB model of its part
$ufps = Read-Json (Join-Path $Out "ui_script_footprints.json")
$fpsText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_footprints") "Child.SchDoc")))
$fpsAll = @([regex]::Matches($fpsText, "\|RECORD=45\|[^\x00]*") | ForEach-Object { $_.Value + "|" })
$fps0805 = @($fpsAll | Where-Object { $_.Contains("|ModelName=R0805|") }).Count
$fps0603 = @($fpsAll | Where-Object { $_.Contains("|ModelName=R0603|") }).Count
$fpsCur = @($fpsAll | Where-Object { $_.Contains("|ModelType=PCBLIB|") -and $_.Contains("|IsCurrent=T|") }).Count
$fpsOk = ($fpsAll.Count -eq 3) -and ($fps0805 -eq 2) -and ($fps0603 -eq 1) -and ($fpsCur -eq 3) -and ($ufps.ok -eq $true) -and ($ufps.steps_done -eq $ufps.steps_total)
$sheetsOk = $sheetsOk -and $fpsOk; Note-Sheets 'install_test.ps1 footprints fpsOk'
Write-Host "footprints models=$($fpsAll.Count) r0805=$fps0805 r0603=$fps0603 current=$fpsCur $($ufps.steps_done)/$($ufps.steps_total)"
# QUEUE Q-492: libupdate - Tools > Update From Libraries... gave R1 the body and the pins of the library component; the part
# itself (place, unique ID, designator, Comment) is as it was
$uq492 = Read-Json (Join-Path $Out "ui_script_libupdate.json")
$luText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_libupdate") "Child.SchDoc")))
$luAll = @([regex]::Matches($luText, '\|RECORD=\d+\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
$luPart = @($luAll | Where-Object { $_.StartsWith('|RECORD=1|') })
$luPins = @($luAll | Where-Object { $_.StartsWith('|RECORD=2|') })
$luBody = @($luAll | Where-Object { $_.StartsWith('|RECORD=14|') })
$luSelf = ($luPart.Count -eq 1) -and $luPart[0].Contains('|Location.X=300|') -and $luPart[0].Contains('|Location.Y=300|') -and $luPart[0].Contains('|UniqueID=ABCDEFGH|') -and $luPart[0].Contains('|ComponentDescription=Resistor|')
$luPinsOk = ($luPins.Count -eq 2) -and (@($luPins | Where-Object { $_.Contains('|Name=A|') -and $_.Contains('|PinLength=10|') }).Count -eq 1) -and (@($luPins | Where-Object { $_.Contains('|Name=B|') -and $_.Contains('|PinLength=10|') }).Count -eq 1)
$luBodyOk = ($luBody.Count -eq 1) -and $luBody[0].Contains('|Location.Y=296|') -and $luBody[0].Contains('|Corner.Y=304|')
$luTexts = @($luAll | Where-Object { $_.Contains('|Text=R1|') -or $_.Contains('|Text=10k|') }).Count -eq 2
$q492Ok = $luSelf -and $luPinsOk -and $luBodyOk -and $luTexts -and ($uq492.ok -eq $true) -and ($uq492.steps_done -eq $uq492.steps_total)
$sheetsOk = $sheetsOk -and $q492Ok; Note-Sheets 'install_test.ps1 Q-492 q492Ok'
Write-Host "Q-492 libupdate part=$luSelf pins=$luPinsOk body=$luBodyOk texts=$luTexts $($uq492.steps_done)/$($uq492.steps_total)"
# QUEUE Q-340 step 2: paramgrid - Parameters grid Add / Duplicate / Value dropdown / Lock / Visible / Show Parameter Name; the
# saved Child.SchDoc holds Parameter1=5% on R1 and on its copy, and ShowName=T and the lock (ReadOnlyState=3, Q-355) on exactly one; one of the two Comments is locked too
$uq340 = Read-Json (Join-Path $Out "ui_script_paramgrid.json")
$pgText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_paramgrid") "Child.SchDoc")))
$pgRecs = @([regex]::Matches($pgText, '\|RECORD=41\|[^\x00]*') | ForEach-Object { $_.Value + '|' } | Where-Object { $_.Contains('|Name=Parameter1|') })
$pgComment = @([regex]::Matches($pgText, '\|RECORD=41\|[^\x00]*') | ForEach-Object { $_.Value + '|' } | Where-Object { $_.Contains('|Name=Comment|') -and $_.Contains('|ReadOnlyState=3|') }).Count -eq 1
$pgTwo = $pgRecs.Count -eq 2
$pgFive = $pgTwo -and (@($pgRecs | Where-Object { $_.Contains('|Text=5%|') }).Count -eq 2)
$pgShow = @($pgRecs | Where-Object { $_.Contains('|ShowName=T|') }).Count -eq 1
$pgLock = (@($pgRecs | Where-Object { $_.Contains('|ReadOnlyState=3|') }).Count -eq 1) -and (@($pgRecs | Where-Object { $_.Contains('|ReadOnlyState=') }).Count -eq 1)
$q340Ok = $pgTwo -and $pgFive -and $pgShow -and $pgLock -and $pgComment -and ($uq340.ok -eq $true) -and ($uq340.steps_done -eq $uq340.steps_total)
$sheetsOk = $sheetsOk -and $q340Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q340Ok'
Write-Host "Q-340 paramgrid two=$pgTwo five=$pgFive show=$pgShow lock=$pgLock comment=$pgComment $($uq340.steps_done)/$($uq340.steps_total)"
# QUEUE Q-349: partprops - the placed DUAL is saved as part 2 with the lock of its designator; the lock of the sub-part was
# taken off after the reopen
$uq349 = Read-Json (Join-Path $Out "ui_script_partprops.json")
$ppText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_partprops") "Child.SchDoc")))
$ppRecs = @([regex]::Matches($ppText, '\|RECORD=1\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
$ppDual = @($ppRecs | Where-Object { $_ -match '\|LibReference=DUAL\|' })
$ppPart = ($ppDual.Count -eq 1) -and ($ppDual[0] -match '\|CurrentPartId=2\|')
$ppDes = ($ppDual.Count -eq 1) -and $ppDual[0].Contains('|DesignatorLocked=T|') -and (@($ppRecs | Where-Object { $_.Contains('|DesignatorLocked=') }).Count -eq 1)
$ppNoPart = ($ppDual.Count -eq 1) -and $ppDual[0].Contains('|PartIDLocked=F|') -and (@($ppRecs | Where-Object { $_.Contains('|PartIDLocked=') }).Count -eq 1)
# the part had no footprint; Properties gave it one
$ppFoot = [regex]::Matches($ppText, '(?i)\|RECORD=45\|[^\x00]*\|ModelName=SOIC14\|').Count -eq 1
$q349Ok = $ppPart -and $ppDes -and $ppNoPart -and $ppFoot -and ($uq349.ok -eq $true) -and ($uq349.steps_done -eq $uq349.steps_total)
$sheetsOk = $sheetsOk -and $q349Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q349Ok'
Write-Host "Q-349 partprops part=$ppPart designator=$ppDes unlocked=$ppNoPart footprint=$ppFoot $($uq349.steps_done)/$($uq349.steps_total)"
# Q-250: damagedlibs - two damaged libraries and a board with an unusable rule length open and Messages names what could not be read (all patches hit once)
$uq250 = Read-Json (Join-Path $Out "ui_script_damagedlibs.json")
$q250Patch = ((Get-Content -Raw -LiteralPath (Join-Path $Out "patch_damagedlibs.txt")).Trim() -eq "1 1 1")
$q250Ok = $q250Patch -and ($uq250.ok -eq $true) -and ($uq250.steps_done -eq $uq250.steps_total)
$sheetsOk = $sheetsOk -and $q250Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q250Ok'
Write-Host "Q-250 damagedlibs patch=$q250Patch $($uq250.steps_done)/$($uq250.steps_total)"
# Q-355: paramstate - the Comment with a value locked alone (ReadOnlyState=2) has a closed lock, unlocked it is saved with 1; a name locked alone (1) stays so while the value changes
$uq355 = Read-Json (Join-Path $Out "ui_script_paramstate.json")
$psText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_paramstate") "Child.SchDoc")))
$psRecs = @([regex]::Matches($psText, '\|RECORD=41\|[^\x00]*') | ForEach-Object { $_.Value + '|' })
$psComment = @($psRecs | Where-Object { $_.Contains('|Name=Comment|') })
$psRule = @($psRecs | Where-Object { $_.Contains('|Name=Rule|') })
$psPatch = ((Get-Content -Raw -LiteralPath (Join-Path $Out "patch_paramstate.txt")).Trim() -eq "1 1")
$psValue = ($psComment.Count -eq 1) -and $psComment[0].Contains('|Text=22k|') -and $psComment[0].Contains('|ReadOnlyState=1|')
$psName = ($psRule.Count -eq 1) -and $psRule[0].Contains('|Text=Width2|') -and $psRule[0].Contains('|ReadOnlyState=1|')
$q355Ok = $psPatch -and $psValue -and $psName -and ($uq355.ok -eq $true) -and ($uq355.steps_done -eq $uq355.steps_total)
$sheetsOk = $sheetsOk -and $q355Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q355Ok'
Write-Host "Q-355 paramstate patch=$psPatch value=$psValue name=$psName $($uq355.steps_done)/$($uq355.steps_total)"
# Q-355: paramlockfields - the locked net class of a directive and the locked sheet number took their new values after they were unlocked, no lock is left
$uq355f = Read-Json (Join-Path $Out "ui_script_paramlockfields.json")
function Get-Pl355([string]$doc, [string]$name) {
    $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_paramlockfields") $doc)))
    return @([regex]::Matches($t, '\|RECORD=41\|[^\x00]*') | ForEach-Object { $_.Value + '|' } | Where-Object { $_.Contains("|Name=$name|") })
}
$plClass = @(Get-Pl355 "Child.SchDoc" "ClassName")
$plTop = @(Get-Pl355 "Top.SchDoc" "SheetNumber")
$plChild = @(Get-Pl355 "Child.SchDoc" "SheetNumber")
$plPatch = ((Get-Content -Raw -LiteralPath (Join-Path $Out "patch_paramlockfields.txt")).Trim() -eq "1 1")
$plNet = ($plClass.Count -eq 1) -and $plClass[0].Contains('|Text=Clocks|') -and -not $plClass[0].Contains('|ReadOnlyState=')
$plNum = ($plTop.Count -eq 1) -and $plTop[0].Contains('|Text=1|') -and -not $plTop[0].Contains('|ReadOnlyState=') -and ($plChild.Count -eq 1) -and $plChild[0].Contains('|Text=2|')
$q355fOk = $plPatch -and $plNet -and $plNum -and ($uq355f.ok -eq $true) -and ($uq355f.steps_done -eq $uq355f.steps_total)
$sheetsOk = $sheetsOk -and $q355fOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q355fOk'
Write-Host "Q-355 paramlockfields patch=$plPatch net=$plNet number=$plNum $($uq355f.steps_done)/$($uq355f.steps_total)"
# Q-212: --text-bench measured 60 frames of the most text-heavy sample sheet, the report names no file
$tb = Read-Json $tbF
$textBenchOk = ($tb.ok -eq $true) -and ($tb.frames -eq 60) -and ($tb.ms_p95 -gt 0) -and ($tb.texts -gt 0) -and ("$($tb.sheet)".StartsWith("sheet 1 of ")) -and (-not ((Get-Content -Raw -LiteralPath $tbF).Contains(".SchDoc")))
$sheetsOk = $sheetsOk -and $textBenchOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $textBenchOk'
Write-Host "Q-212 text bench $textBenchOk sheet=$($tb.sheet) texts=$($tb.texts) p95=$($tb.ms_p95) ms"
# Q-237: --mcad-snapshot wrote the board of the sample: exit 0, the stdout line, one board at the origin with an outline
# and parts, every STEP file the JSON names is there
$q237 = @($false)
try {
  $ms = [System.IO.File]::ReadAllText($msF, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
  $msOut = [System.IO.File]::ReadAllText($msLog, [System.Text.Encoding]::UTF8)
  $msB = @($ms.boards)[0]
  $msParts = @($msB.parts).Count
  $msNames = @($ms.files.PSObject.Properties)
  $msStep = ($msNames.Count -gt 0) -and (@($msNames | ForEach-Object { $_.Name }) -ccontains "board:$($msB.board_id)")
  foreach ($n in $msNames) {
    $msT = ""; $msP2 = Join-Path $msDir $n.Value
    if (Test-Path -LiteralPath $msP2) { $msT = [System.IO.File]::ReadAllText($msP2) }
    $msStep = $msStep -and $msT.StartsWith("ISO-10303-21;")
  }
  $msAt = (@($msB.transform_4x4) | ForEach-Object { @($_ | ForEach-Object { [int]$_ }) -join "," }) -join ";"
  $q237 = @(($msExit -eq 0), $msOut.StartsWith("mcad-snapshot: Demo " + [char]0x2013 + " 1 board, $msParts parts,"),
    ((@($ms.boards).Count -eq 1) -and ($msParts -gt 0) -and (@($msB.board_spec.outline.segments).Count -ge 4)),
    ($msAt -eq "1,0,0,0;0,1,0,0;0,0,1,0;0,0,0,1"), $msStep)
} catch { $q237 = @($false, "$_") }
$q237Ok = ($q237.Count -eq 5) -and (@($q237 | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q237Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q237Ok'
Write-Host "Q-237 mcad snapshot $q237Ok $($q237 -join ' ')"
# Q-225 (D-111): --export-design wrote the sample's design facts and the PNG tiles of both sheets: exit 0, the stdout
# line with the counts, R1 (footprint, pins, not fitted in "Without R1"), GND with R1-1, both sheets with 150 dpi tiles
# whose PNG files exist with the listed pixel size, nothing left unexported, no load error, no absolute path of the PC
$q225 = @($false); $q225Tiles = 0
try {
  $edRaw = [System.IO.File]::ReadAllText((Join-Path $edDir "design.json"), [System.Text.Encoding]::UTF8)
  $ed = $edRaw | ConvertFrom-Json
  $edOut = [System.IO.File]::ReadAllText($edLog, [System.Text.Encoding]::UTF8)
  $edR1 = @($ed.parts | Where-Object { $_.designator -eq "R1" })
  $edGnd = @($ed.nets | Where-Object { $_.name -eq "GND" })
  $edSheets = @($ed.sheets)
  $edTilesOk = ($edSheets.Count -eq 2)
  foreach ($sh in $edSheets) {
    $ts = @($sh.tiles | Where-Object { $_ })
    $edTilesOk = $edTilesOk -and ($sh.tile_dpi -eq 150) -and ($ts.Count -gt 0)
    foreach ($t in $ts) {
      $q225Tiles++
      $tf = Join-Path $edDir ("$($t.file)" -replace "/", "\")
      $hb = [byte[]]@(); if (Test-Path -LiteralPath $tf) { $hb = [System.IO.File]::ReadAllBytes($tf) }
      $pngOk = ($hb.Count -ge 24) -and ($hb[0] -eq 0x89) -and ($hb[1] -eq 0x50) -and ($hb[2] -eq 0x4E) -and ($hb[3] -eq 0x47)
      if ($pngOk) {
        $pw = ([int64]$hb[16] -shl 24) + ([int64]$hb[17] -shl 16) + ([int64]$hb[18] -shl 8) + [int64]$hb[19]
        $ph = ([int64]$hb[20] -shl 24) + ([int64]$hb[21] -shl 16) + ([int64]$hb[22] -shl 8) + [int64]$hb[23]
        $pngOk = ($pw -eq [int64]$t.width_px) -and ($ph -eq [int64]$t.height_px)
      }
      $edTilesOk = $edTilesOk -and $pngOk
    }
  }
  $edMd = [System.IO.File]::ReadAllText((Join-Path $edDir "design.md"), [System.Text.Encoding]::UTF8)
  $edLine = "export-design: Demo " + [char]0x2013 + " $(@($ed.parts).Count) parts,"
  $q225 = @(($edExit -eq 0), ($edOut.StartsWith($edLine) -and $edOut.Contains("$q225Tiles sheet tiles")),
    (($ed.format -eq "tracetium-design-export") -and ($ed.format_version -eq 1)),
    (($edR1.Count -eq 1) -and ($edR1[0].footprint -eq "R0603") -and (@($edR1[0].pins).Count -eq 2) -and ((@($edR1[0].not_fitted_in) -join "|") -eq "Without R1")),
    (($edGnd.Count -eq 1) -and (@($edGnd[0].pins) -contains "R1-1")),
    ((($edSheets | ForEach-Object { $_.document }) -join "|") -eq "Top.SchDoc|Child.SchDoc"), $edTilesOk,
    ((@($ed.not_exported_yet).Count -eq 0) -and (@($ed.load_errors).Count -eq 0)),
    ($edMd.StartsWith("# Design export: Demo`n") -and $edMd.Contains("(sheets/01-")),
    ((-not $edRaw.Contains($Out)) -and (-not $edRaw.Contains(($Out -replace "\\", "\\")))))
} catch { $q225 = @($false, "$_") }
$q225Ok = (@($q225 | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q225.Count -eq 10)
$sheetsOk = $sheetsOk -and $q225Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q225Ok'
Write-Host "Q-225 export design $q225Ok checks=$($q225 -join ',') tiles=$q225Tiles"
# QUEUE Q-054: ecoclasses - classes and a differential pair from the sheet to the board. The saved board has the net
# class Signals with the three nets (a new Classes6 record of KIND 0), the differential pair D on D_P / D_N beside
# the board's own pair DP, its class Fast (KIND 6) and the sheet's component class Child with the two new parts; the
# saved sheet has the three directives with their parameters
$uq54 = Read-Json (Join-Path $Out "ui_script_ecoclasses.json")
$e54Doc = Join-Path (Join-Path $Out "sample_ecoclasses") "Demo.PcbDoc"
$e54c = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e54Doc "Classes6/Data"))
$e54p = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e54Doc "DifferentialPairs6/Data"))
$e54s = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_ecoclasses") "Child.SchDoc") "FileHeader"))
$e54n = { param($text, $what) ([regex]::Matches($text, [regex]::Escape($what))).Count }
$ecoclassesSaved = @(
  ((& $e54n $e54c "|NAME=Signals|KIND=0|SUPERCLASS=FALSE|M0=D_N|M1=D_P|M2=SIG|") -eq 1),
  ((& $e54n $e54c "|NAME=Fast|KIND=6|SUPERCLASS=FALSE|M0=D|") -eq 1),
  ((& $e54n $e54c "|NAME=Child|KIND=1|SUPERCLASS=FALSE|M0=R1|M1=R2|M2=R3|") -eq 1),
  (((& $e54n $e54p "|NAME=D|POSITIVENETNAME=D_P|NEGATIVENETNAME=D_N") -eq 1) -and ((& $e54n $e54p "|NAME=DP|POSITIVENETNAME=DP_P|NEGATIVENETNAME=DP_N") -eq 1)),
  ((& $e54n $e54s "|Text=Signals|Name=ClassName|") -eq 3),
  (((& $e54n $e54s "|Text=True|Name=DifferentialPair|") -eq 2) -and ((& $e54n $e54s "|Text=Fast|Name=DifferentialPairClassName|") -eq 2))
)
$q054Ok = (@($ecoclassesSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoclassesSaved.Count -eq 6) -and ($uq54.ok -eq $true) -and ($uq54.steps_done -eq $uq54.steps_total)
$sheetsOk = $sheetsOk -and $q054Ok; Note-Sheets 'install_test.ps1:2087 $sheetsOk = $sheetsOk -and $q054Ok'
Write-Host "Q-054 ecoclasses $ecoclassesSaved"
# QUEUE Q-054 phase 6: ecoparams - the parameters of a part on its board component. The saved board has ONE group
# of R1's own parameters with the one parameter left (Tolerance = 5%; Rating came and went), the saved sheet has the
# parameter with that value
$uq54p = Read-Json (Join-Path $Out "ui_script_ecoparams.json")
$e54pDoc = Join-Path (Join-Path $Out "sample_ecoparams") "Demo.PcbDoc"
$e54pp = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e54pDoc "PrimitiveParameters/Data"))
$e54ph = Get-CfbStream $e54pDoc "PrimitiveParameters/Header"
$e54ps = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_ecoparams") "Child.SchDoc") "FileHeader"))
$ecoparamsSaved = @(
  ((& $e54n $e54pp "|ID=Component#0|VARIANTGUID=|COUNT=1") -eq 1),
  ((& $e54n $e54pp "|NAME=Tolerance|VALUE=5%|ISIMPORTED=TRUE") -eq 1),
  ((-not $e54pp.Contains("Rating")) -and ((& $e54n $e54pp "|NAME=") -eq 1)),
  (($e54ph.Length -eq 4) -and ($e54ph[0] -eq 1) -and ($e54ph[1] -eq 0) -and ($e54ph[2] -eq 0) -and ($e54ph[3] -eq 0)),
  (((& $e54n $e54ps "|Text=5%|Name=Tolerance|") -eq 1) -and (-not $e54ps.Contains("Name=Rating")))
)
$q054pOk = (@($ecoparamsSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoparamsSaved.Count -eq 5) -and ($uq54p.ok -eq $true) -and ($uq54p.steps_done -eq $uq54p.steps_total)
$sheetsOk = $sheetsOk -and $q054pOk; Note-Sheets 'install_test.ps1:2105 $sheetsOk = $sheetsOk -and $q054pOk'
Write-Host "Q-054 ecoparams $ecoparamsSaved"
# QUEUE Q-117: ecoparamsback - the board's parameter list goes back to the sheet. The saved sheet has Tolerance with
# the board's value 1% and no Rating; the saved board still has ONE parameter, Tolerance = 1%
$uq117 = Read-Json (Join-Path $Out "ui_script_ecoparamsback.json")
$q117d = Join-Path (Join-Path $Out "sample_ecoparamsback") "Demo.PcbDoc"
$q117p = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q117d "PrimitiveParameters/Data"))
$q117s = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_ecoparamsback") "Child.SchDoc") "FileHeader"))
$ecoparamsbackSaved = @(
  ((& $e54n $q117s "|Text=1%|Name=Tolerance|") -eq 1),
  ((-not $q117s.Contains("Name=Rating")) -and (-not $q117s.Contains("Text=5%"))),
  (((& $e54n $q117p "|NAME=Tolerance|VALUE=1%|ISIMPORTED=TRUE") -eq 1) -and ((& $e54n $q117p "|NAME=") -eq 1))
)
$q117Ok = (@($ecoparamsbackSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoparamsbackSaved.Count -eq 3) -and ($uq117.ok -eq $true) -and ($uq117.steps_done -eq $uq117.steps_total)
$sheetsOk = $sheetsOk -and $q117Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q117Ok'
Write-Host "Q-117 ecoparamsback $ecoparamsbackSaved"
# QUEUE Q-054 phase 7: classgen - Project > Project Options. The saved project file has the sheet's component class
# switched on again (the key written into its document section), the project's own pair suffix after the parameter
# section and nothing else new
$uq54g = Read-Json (Join-Path $Out "ui_script_classgen.json")
$e54g = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_classgen") "Demo.PrjPcb")))
$classgenSaved = @(
  ((& $e54n $e54g "DocumentPath=Child.SchDoc`r`nClassGenCCAutoEnabled=1`r`n") -eq 1),
  ((& $e54n $e54g "ClassGenCCAutoEnabled=") -eq 1),
  ((& $e54n $e54g "Value=B`r`n[DiffPairSuffix1]`r`nPositive=_H`r`nNegative=_L`r`n[") -eq 1),
  (-not $e54g.Contains("[PrjClassGen]"))
)
$q054gOk = (@($classgenSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($classgenSaved.Count -eq 4) -and ($uq54g.ok -eq $true) -and ($uq54g.steps_done -eq $uq54g.steps_total)
$sheetsOk = $sheetsOk -and $q054gOk; Note-Sheets 'install_test.ps1:2119 $sheetsOk = $sheetsOk -and $q054gOk'
Write-Host "Q-054 classgen $classgenSaved"
# QUEUE Q-173: ecorooms - Generate Rooms of Child.SchDoc. The saved project file has the key in the sheet's section,
# the saved board ONE room record as RefEDA writes it after Update PCB (N-056: name = class, InComponentClass scope,
# priority 1, the 2000 x 1000 mil rectangle at the origin, last vertex = first)
$uq173 = Read-Json (Join-Path $Out "ui_script_ecorooms.json")
$q173d = Join-Path (Join-Path $Out "sample_ecorooms") "Demo.PcbDoc"
$q173r = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q173d "Rules6/Data"))
$q173p = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_ecorooms") "Demo.PrjPcb")))
$ecoroomsSaved = @(
  ((& $e54n $q173p "DocumentPath=Child.SchDoc`r`nClassGenCCAutoRoomEnabled=1`r`n") -eq 1),
  ((& $e54n $q173r "|RULEKIND=RoomDefinition|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InComponentClass('Child')|SCOPE2EXPRESSION=All|NAME=Child|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=") -eq 1),
  (((& $e54n $q173r "|VX0=0mil|VY0=0mil|") -eq 1) -and ((& $e54n $q173r "|VX1=2000mil|VY1=0mil|") -eq 1) -and ((& $e54n $q173r "|VX2=2000mil|VY2=1000mil|") -eq 1) -and ((& $e54n $q173r "|VX3=0mil|VY3=1000mil|") -eq 1) -and ((& $e54n $q173r "|VX4=0mil|VY4=0mil|") -eq 1)),
  ((& $e54n $q173r "|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=TRUE|LOCKCOMPONENTS=FALSE") -eq 1)
)
$q173Ok = (@($ecoroomsSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoroomsSaved.Count -eq 4) -and ($uq173.ok -eq $true) -and ($uq173.steps_done -eq $uq173.steps_total)
$sheetsOk = $sheetsOk -and $q173Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q173Ok'
Write-Host "Q-173 ecorooms $ecoroomsSaved"
# QUEUE Q-303: diffrules - rooms and rules of directives in the Differences window (both patches of Child.SchDoc hit
# once). The saved board keeps the rule the directive made (UniqueID RUL, scope SIG, priority 1; max width changed in
# Design > Rules...) and the room, although the directive is gone from the saved sheet: neither is ever removed
$uq303 = Read-Json (Join-Path $Out "ui_script_diffrules.json")
$q303d = Join-Path $Out "sample_diffrules"
$q303r = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path $q303d "Demo.PcbDoc") "Rules6/Data"))
$q303s = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $q303d "Child.SchDoc")))
$q303hF = Join-Path $Out "patch_diffrules.txt"
$q303h = ""
if (Test-Path $q303hF) { $q303h = (Get-Content $q303hF -Raw).Trim() }
$diffrulesSaved = @(
  ($q303h -eq "1 1"),
  ((& $e54n $q303r "|SCOPE1EXPRESSION=InNet('SIG')|SCOPE2EXPRESSION=All|NAME=W|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=RUL|DEFINEDBYLOGICALDOCUMENT=TRUE|MAXLIMIT=27.5591mil|") -eq 1),
  ((& $e54n $q303r "|RULEKIND=RoomDefinition|") -eq 1),
  (-not $q303s.Contains("UniqueID=RUL|"))
)
$q303Ok = (@($diffrulesSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($diffrulesSaved.Count -eq 4) -and ($uq303.ok -eq $true) -and ($uq303.steps_done -eq $uq303.steps_total)
$sheetsOk = $sheetsOk -and $q303Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q303Ok'
Write-Host "Q-303 diffrules $diffrulesSaved $($uq303.steps_done)/$($uq303.steps_total)"
# QUEUE Q-117: compnets - Generate Net Classes for Components. The saved project file has the option on (a new
# [PrjClassGen] section - the sample has none), the saved board a net class R1_Nets with the two nets of R1's pins
$uq117c = Read-Json (Join-Path $Out "ui_script_compnets.json")
$q117cp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_compnets") "Demo.PrjPcb")))
$q117cc = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_compnets") "Demo.PcbDoc") "Classes6/Data"))
$compnetsSaved = @(
  ((& $e54n $q117cp "[PrjClassGen]`r`nNetClassAutoCompEnabled=1`r`n") -eq 1),
  ((& $e54n $q117cc "|NAME=R1_Nets|KIND=0|SUPERCLASS=FALSE|M0=GND|M1=SIG|") -eq 1)
)
$q117cOk = (@($compnetsSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($compnetsSaved.Count -eq 2) -and ($uq117c.ok -eq $true) -and ($uq117c.steps_done -eq $uq117c.steps_total)
$sheetsOk = $sheetsOk -and $q117cOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q117cOk'
Write-Host "Q-117 compnets $compnetsSaved"
# QUEUE Q-487: netclassopts - the project file has the options for bus sections and named signal harnesses on
$uq487 = Read-Json (Join-Path $Out "ui_script_netclassopts.json")
$q487p = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_netclassopts") "Demo.PrjPcb")))
$netclassoptsOk = ((& $e54n $q487p "[PrjClassGen]`r`nNetClassSeparateForBusSections=1`r`nNetClassAutoNamedHarnessEnabled=1`r`n") -eq 1) -and ($uq487.ok -eq $true) -and ($uq487.steps_done -eq $uq487.steps_total)
$sheetsOk = $sheetsOk -and $netclassoptsOk; Note-Sheets 'install_test.ps1 Q-487 netclassoptsOk'
Write-Host "Q-487 netclassopts $netclassoptsOk $($uq487.steps_done) / $($uq487.steps_total)"
# QUEUE Q-171: q171dir - the directive placed from the Active Bar was mirrored / turned on the cursor and saved
# (Child.SchDoc: the sample's directive plus one named Parameter Set with Orientation=1); the project file holds
# Generate Net Classes for Buses back on after Set To Installation Defaults (one key, value 1)
$uq171 = Read-Json (Join-Path $Out "ui_script_q171dir.json")
$q171s = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q171dir") "Child.SchDoc") "FileHeader"))
$q171r = @($q171s -split [regex]::Escape("|RECORD=") | Select-Object -Skip 1 | Where-Object { $_.StartsWith("43|") })
$q171p = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q171dir") "Demo.PrjPcb")))
$q171dirSaved = @(
  ($q171r.Count -eq 2),
  (@($q171r | Where-Object { $_.Contains("|Name=Parameter Set") -and $_.Contains("|Orientation=1") }).Count -eq 1),
  (((& $e54n $q171p "NetClassAutoBusEnabled=1`r`n") -eq 1) -and (-not $q171p.Contains("NetClassAutoBusEnabled=0")))
)
$q171Ok = (@($q171dirSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171dirSaved.Count -eq 3) -and ($uq171.ok -eq $true) -and ($uq171.steps_done -eq $uq171.steps_total)
$sheetsOk = $sheetsOk -and $q171Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171Ok'
Write-Host "Q-171 q171dir $q171dirSaved"
# QUEUE Q-171: q171dirm - two directives edited together in the Properties panel and saved: Child.SchDoc holds the
# sample's directive plus two new ones, two parameters ClassName = Signals and two DifferentialPair = True
$uq171m2 = Read-Json (Join-Path $Out "ui_script_q171dirm.json")
$q171ms = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q171dirm") "Child.SchDoc") "FileHeader"))
$q171mr = @($q171ms -split [regex]::Escape("|RECORD=") | Select-Object -Skip 1)
$q171dirmSaved = @(
  (@($q171mr | Where-Object { $_.StartsWith("43|") }).Count -eq 3),
  (@($q171mr | Where-Object { $_.StartsWith("41|") -and $_.Contains("|Name=ClassName") -and $_.Contains("|Text=Signals") }).Count -eq 2),
  (@($q171mr | Where-Object { $_.StartsWith("41|") -and $_.Contains("|Name=DifferentialPair") -and $_.Contains("|Text=True") }).Count -eq 2)
)
$q171m2Ok = (@($q171dirmSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171dirmSaved.Count -eq 3) -and ($uq171m2.ok -eq $true) -and ($uq171m2.steps_done -eq $uq171m2.steps_total)
$sheetsOk = $sheetsOk -and $q171m2Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171m2Ok'
Write-Host "Q-171 q171dirm $q171dirmSaved"
# QUEUE Q-171: q171cm - the Connection Matrix set in Project Options is stored: one [ERC Connection Matrix] section of
# 17 rows of 17 letters, L3 (Output Pin) with E in column 3, every other cell N (the Input Pin / Output Port pair went
# back to No Report)
$uq171c = Read-Json (Join-Path $Out "ui_script_q171cm.json")
$q171cp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q171cm") "Demo.PrjPcb")))
$q171cSec = (($q171cp -split [regex]::Escape("[ERC Connection Matrix]`r`n"))[-1] -split [regex]::Escape("`r`n["))[0]
$q171cm = @($q171cSec -split "`r`n" | Where-Object { $_.StartsWith("L") } | ForEach-Object { ,@($_ -split "=", 2) })
$q171cmSaved = @(
  ((& $e54n $q171cp "[ERC Connection Matrix]`r`n") -eq 1),
  (($q171cm.Count -eq 17) -and ((@(for ($i = 0; $i -lt $q171cm.Count; $i++) { ($q171cm[$i][0] -eq ("L" + ($i + 1))) -and ($q171cm[$i][1].Length -eq 17) }) | Where-Object { $_ -ne $true }).Count -eq 0)),
  ((($q171cm | ForEach-Object { $_[1] }) -join "") -ceq (("N" * 36) + "E" + ("N" * 252)))
)
$q171cOk = (@($q171cmSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171cmSaved.Count -eq 3) -and ($uq171c.ok -eq $true) -and ($uq171c.steps_done -eq $uq171c.steps_total)
$sheetsOk = $sheetsOk -and $q171cOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171cOk'
Write-Host "Q-171 q171cm $q171cmSaved"
# QUEUE Q-171: q171er - the Error Reporting levels set in Project Options are stored: one [Electrical Rules Check]
# section with Type10=3 (Nets with no driving source: Fatal Error) and Type1=0 (Off-grid object: No Report) and no
# other Type line (Set To Installation Defaults was left with Esc - nothing written)
$uq171e = Read-Json (Join-Path $Out "ui_script_q171er.json")
$q171ep = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q171er") "Demo.PrjPcb")))
$q171eSec = (($q171ep -split [regex]::Escape("[Electrical Rules Check]`r`n"))[-1] -split [regex]::Escape("`r`n["))[0]
$q171es = @($q171eSec -split "`r`n" | Where-Object { $_.StartsWith("Type") })
$q171erSaved = @(
  ((& $e54n $q171ep "[Electrical Rules Check]`r`n") -eq 1),
  (($q171es.Count -eq 2) -and ($q171es -ccontains "Type1=0") -and ($q171es -ccontains "Type10=3"))
)
$q171eOk = (@($q171erSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171erSaved.Count -eq 2) -and ($uq171e.ok -eq $true) -and ($uq171e.steps_done -eq $uq171e.steps_total)
$sheetsOk = $sheetsOk -and $q171eOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171eOk'
Write-Host "Q-171 q171er $q171erSaved"
# QUEUE Q-171: q171par - the project parameters set in Project Options are stored: [Parameter1] Revision = C (the
# value changed in place) and [Parameter2] Customer = Lab, no third one (Remove was undone by Refresh, then Esc)
$uq171p = Read-Json (Join-Path $Out "ui_script_q171par.json")
$q171pp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q171par") "Demo.PrjPcb")))
$q171parSaved = @(
  ($q171pp.Contains("[Parameter1]`r`nName=Revision`r`nValue=C`r`n")),
  ($q171pp.Contains("[Parameter2]`r`nName=Customer`r`nValue=Lab`r`n")),
  ((& $e54n $q171pp "`r`n[Parameter") -eq 2)
)
$q171pOk = (@($q171parSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171parSaved.Count -eq 3) -and ($uq171p.ok -eq $true) -and ($uq171p.steps_done -eq $uq171p.steps_total)
$sheetsOk = $sheetsOk -and $q171pOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171pOk'
Write-Host "Q-171 q171par $q171parSaved"
# QUEUE Q-171: q171mc - the Designator Format set in Project Options is stored once, in [Design], as
# $Component$ChannelAlpha (Set To Installation Defaults was left with Esc - nothing written)
$uq171m = Read-Json (Join-Path $Out "ui_script_q171mc.json")
$q171mp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q171mc") "Demo.PrjPcb")))
$q171md = (($q171mp -split [regex]::Escape("[Design]`r`n"), 2)[-1] -split [regex]::Escape("`r`n["))[0]
$q171mcSaved = @(
  ((& $e54n $q171mp "ChannelDesignatorFormatString=") -eq 1),
  (@($q171md -split "`r`n") -ccontains 'ChannelDesignatorFormatString=$Component$ChannelAlpha')
)
$q171mOk = (@($q171mcSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q171mcSaved.Count -eq 2) -and ($uq171m.ok -eq $true) -and ($uq171m.steps_done -eq $uq171m.steps_total)
$sheetsOk = $sheetsOk -and $q171mOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q171mOk'
Write-Host "Q-171 q171mc $q171mcSaved"
# QUEUE Q-096: ecoremove - what Update PCB Document removes is saved. The saved board has two component records left
# (MH1 and R1, R1 with the pattern R0805 - the R0603 one and R2 are gone), three nets (no SIG), seven pads (the two
# of R2 gone, R1's two replaced), and the project file names the added library
$uq96 = Read-Json (Join-Path $Out "ui_script_ecoremove.json")
$e96Doc = Join-Path (Join-Path $Out "sample_ecoremove") "Demo.PcbDoc"
$e96c = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e96Doc "Components6/Data"))
$e96n = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e96Doc "Nets6/Data"))
$e96h = { param($st) $h = Get-CfbStream $e96Doc "$st/Header"; if ($h.Length -ge 4) { [int]$h[0] + 256 * [int]$h[1] + 65536 * [int]$h[2] + 16777216 * [int]$h[3] } else { -1 } }
$e96p = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_ecoremove") "Demo.PrjPcb")))
$ecoremoveSaved = @(
  (((& $e96h "Components6") -eq 2) -and ((& $e54n $e96c "|SOURCEDESIGNATOR=") -eq 2)),
  (((& $e54n $e96c "|PATTERN=R0805") -eq 1) -and (-not $e96c.Contains("|PATTERN=R0603"))),
  ((-not $e96c.Contains("|SOURCEDESIGNATOR=R2|")) -and ((& $e54n $e96c "|SOURCEDESIGNATOR=R1|") -eq 1)),
  (((& $e96h "Nets6") -eq 3) -and (-not $e96n.Contains("|NAME=SIG")) -and ((& $e54n $e96n "|NAME=") -eq 3)),
  ((& $e96h "Pads6") -eq 7),
  ((& $e54n $e96p "DocumentPath=Sample0805.PcbLib") -eq 1)
)
$q096Ok = (@($ecoremoveSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoremoveSaved.Count -eq 6) -and ($uq96.ok -eq $true) -and ($uq96.steps_done -eq $uq96.steps_total)
$sheetsOk = $sheetsOk -and $q096Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q096Ok'
Write-Host "Q-096 ecoremove $ecoremoveSaved"
# QUEUE Q-096 phase 5: ecobodies - a footprint placed from a library comes with its vias and 3D bodies. The saved
# board has R1 with the pattern R0603B (C0603M and R0603 are gone), two via records (the sample's free one, then the
# footprint's with a component index), two body records in both body streams, ONE embedded model (record with the
# sample model's id + its data stream), and the project file names the added library
$uq96b = Read-Json (Join-Path $Out "ui_script_ecobodies.json")
$e96bDoc = Join-Path (Join-Path $Out "sample_ecobodies") "Demo.PcbDoc"
$e96bc = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e96bDoc "Components6/Data"))
$e96bv = Get-CfbStream $e96bDoc "Vias6/Data"
$e96bm = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $e96bDoc "Models/Data"))
$e96bh = { param($st) $h = Get-CfbStream $e96bDoc "$st/Header"; if ($h.Length -ge 4) { [int]$h[0] + 256 * [int]$h[1] + 65536 * [int]$h[2] + 16777216 * [int]$h[3] } else { -1 } }
$e96bn = if ($e96bv.Length -ge 5) { 5 + [int]$e96bv[1] + 256 * [int]$e96bv[2] + 65536 * [int]$e96bv[3] + 16777216 * [int]$e96bv[4] } else { 0 }
$e96bp = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_ecobodies") "Demo.PrjPcb")))
$ecobodiesSaved = @(
  (((& $e54n $e96bc "|PATTERN=R0603B") -eq 1) -and (-not $e96bc.Contains("|PATTERN=C0603M")) -and (-not $e96bc.Contains("|PATTERN=R0603|"))),
  (((& $e96bh "Vias6") -eq 2) -and ($e96bv.Length -gt ($e96bn + 14)) -and ($e96bv[12] -eq 255) -and ($e96bv[13] -eq 255) -and (-not (($e96bv[$e96bn + 12] -eq 255) -and ($e96bv[$e96bn + 13] -eq 255)))),
  (((& $e96bh "ComponentBodies6") -eq 2) -and ((& $e96bh "ShapeBasedComponentBodies6") -eq 2)),
  (((& $e96bh "Models") -eq 1) -and ((& $e54n $e96bm "|ID={5A3D0A11-0000-4000-8000-53414D504C45}|") -eq 1)),
  (((Get-CfbStream $e96bDoc "Models/0").Length -gt 100) -and ((Get-CfbStream $e96bDoc "Models/1").Length -eq 0)),
  ((& $e54n $e96bp "DocumentPath=SampleBody.PcbLib") -eq 1)
)
$q096bOk = (@($ecobodiesSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecobodiesSaved.Count -eq 6) -and ($uq96b.ok -eq $true) -and ($uq96b.steps_done -eq $uq96b.steps_total)
$sheetsOk = $sheetsOk -and $q096bOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q096bOk'
Write-Host "Q-096 ecobodies $ecobodiesSaved"
# QUEUE Q-319: ecoturn - R1 with R0603B turned 90 degrees and flipped to the bottom on the board, saved: R1 on the
# bottom layer, two body records with the same text in both body streams, the extruded one (MODELTYPE 0) keeps
# MODEL.3D.ROTZ=0.000 (the turn is in its vertices) and has BODYPROJECTION=1 (flipped)
$uq319 = Read-Json (Join-Path $Out "ui_script_ecoturn.json")
$t319Doc = Join-Path (Join-Path $Out "sample_ecoturn") "Demo.PcbDoc"
$t319b = { param($st)
  $d = Get-CfbStream $t319Doc "$st/Data"; $i = 0; $out = @()
  while ($i + 5 -le $d.Length) {
    $n = [int]$d[$i + 1] + 256 * [int]$d[$i + 2] + 65536 * [int]$d[$i + 3] + 16777216 * [int]$d[$i + 4]; $r = $i + 5; $i += 5 + $n
    if ($n -ge 22) { $pl = [int]$d[$r + 18] + 256 * [int]$d[$r + 19] + 65536 * [int]$d[$r + 20] + 16777216 * [int]$d[$r + 21]; $out += [System.Text.Encoding]::GetEncoding(28591).GetString($d, $r + 22, [Math]::Min($pl, $n - 22)) } else { $out += "" }
  }
  ,$out
}
$t319p = & $t319b "ComponentBodies6"; $t319s = & $t319b "ShapeBasedComponentBodies6"
$t319x = @($t319p | Where-Object { $_.Contains("|MODEL.MODELTYPE=0|") })
$t319c = @([System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $t319Doc "Components6/Data")).Split([char]0) | Where-Object { $_.Contains("|PATTERN=R0603B") })
$ecoturnSaved = @(
  (($t319c.Count -eq 1) -and $t319c[0].Contains("|LAYER=BOTTOM|")),
  (($t319p.Count -eq 2) -and ($t319s.Count -eq 2) -and ($t319p[0] -ceq $t319s[0]) -and ($t319p[1] -ceq $t319s[1])),
  (($t319x.Count -eq 1) -and $t319x[0].Contains("|MODEL.3D.ROTZ=0.000|") -and $t319x[0].Contains("|BODYPROJECTION=1|"))
)
$q319Ok = (@($ecoturnSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoturnSaved.Count -eq 3) -and ($uq319.ok -eq $true) -and ($uq319.steps_done -eq $uq319.steps_total)
$sheetsOk = $sheetsOk -and $q319Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q319Ok'
Write-Host "Q-319 ecoturn $ecoturnSaved"
# QUEUE Q-321: ecoarcs - R1 with R0603A (one older-form body with 10 mil arc corners) turned 90 degrees and flipped,
# saved: R1 on the bottom, ONE body record in each body stream with the same text (ISSHAPEBASED=TRUE,
# BODYPROJECTION=1, MODEL.3D.ROTZ=0.000), the plain ring polygonized (24 points of 16 bytes), the shape-based twin
# with 8 vertices of 37 bytes, 4 of them arcs, plus the closing vertex
$uq321 = Read-Json (Join-Path $Out "ui_script_ecoarcs.json")
$a321Doc = Join-Path (Join-Path $Out "sample_ecoarcs") "Demo.PcbDoc"
$a321r = { param($st)
  $d = Get-CfbStream $a321Doc "$st/Data"; $i = 0; $out = @()
  while ($i + 5 -le $d.Length) {
    $n = [int]$d[$i + 1] + 256 * [int]$d[$i + 2] + 65536 * [int]$d[$i + 3] + 16777216 * [int]$d[$i + 4]
    $m = [Math]::Max(0, [Math]::Min($n, $d.Length - $i - 5)); $rec = New-Object byte[] $m; [Array]::Copy($d, $i + 5, $rec, 0, $m); $out += ,$rec; $i += 5 + $n
  }
  ,$out
}
$a321u32 = { param($b, $a) [long]$b[$a] + 256 * [long]$b[$a + 1] + 65536 * [long]$b[$a + 2] + 16777216 * [long]$b[$a + 3] }
$a321p = & $a321r "ComponentBodies6"; $a321s = & $a321r "ShapeBasedComponentBodies6"
$a321c = @([System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $a321Doc "Components6/Data")).Split([char]0) | Where-Object { $_.Contains("|PATTERN=R0603A") })
$a321ring = $false
if (($a321p.Count -eq 1) -and ($a321s.Count -eq 1) -and ($a321p[0].Length -ge 22) -and ($a321s[0].Length -ge 22)) {
  $a321pp = $a321p[0]; $a321tt = $a321s[0]; $a321o = 22 + (& $a321u32 $a321pp 18)
  if (($a321pp.Length -ge $a321o + 4) -and ($a321tt.Length -ge $a321o + 4)) {
    $a321enc = [System.Text.Encoding]::GetEncoding(28591); $a321txt = $a321enc.GetString($a321pp, 22, $a321o - 22)
    $a321same = ($a321enc.GetString($a321pp, 0, $a321o) -ceq $a321enc.GetString($a321tt, 0, $a321o))
    $a321np = & $a321u32 $a321pp $a321o; $a321n = & $a321u32 $a321tt $a321o; $a321arcs = 0
    if ($a321tt.Length -eq $a321o + 4 + ($a321n + 1) * 37) { for ($a321k = 0; $a321k -lt $a321n; $a321k++) { if ($a321tt[$a321o + 4 + $a321k * 37] -eq 1) { $a321arcs++ } } }
    $a321ring = $a321same -and $a321txt.Contains("|ISSHAPEBASED=TRUE|") -and $a321txt.Contains("|BODYPROJECTION=1|") -and $a321txt.Contains("|MODEL.3D.ROTZ=0.000|") -and ($a321np -eq 24) -and ($a321pp.Length -eq $a321o + 4 + $a321np * 16) -and ($a321n -eq 8) -and ($a321tt.Length -eq $a321o + 4 + ($a321n + 1) * 37) -and ($a321arcs -eq 4)
  }
}
$ecoarcsSaved = @(
  (($a321c.Count -eq 1) -and $a321c[0].Contains("|LAYER=BOTTOM|")),
  (($a321p.Count -eq 1) -and ($a321s.Count -eq 1)),
  $a321ring
)
$q321Ok = (@($ecoarcsSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ecoarcsSaved.Count -eq 3) -and ($uq321.ok -eq $true) -and ($uq321.steps_done -eq $uq321.steps_total)
$sheetsOk = $sheetsOk -and $q321Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q321Ok'
Write-Host "Q-321 ecoarcs $ecoarcsSaved"
# QUEUE Q-437: bodies2d - the 2D board view draws the 3D bodies; Object Visibility hides them, Draft drops the hatch
$uq437 = Read-Json (Join-Path $Out "ui_script_bodies2d.json")
$q437Ok = ($uq437.ok -eq $true) -and ($uq437.steps_done -eq $uq437.steps_total)
$sheetsOk = $sheetsOk -and $q437Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q437Ok'
Write-Host "Q-437 bodies2d $q437Ok $($uq437.steps_done) / $($uq437.steps_total)"
# QUEUE Q-116: orderpcb - File > Fabrication Outputs > Order PCB... > Save Package. The saved zip holds manifest.json
# and every file the manifest lists (same size), among them both copper layers, the outline, a drill file, the BOM
# and the pick-and-place file; the manifest says 2 copper layers, 40 x 30 mm, quantity 5 and the board document
$uq116 = Read-Json (Join-Path $Out "ui_script_orderpcb.json")
$o116p = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_orderpcb") "Project Outputs for Demo") "Order") "Demo_Demo.zip"
$o116n = @(); $o116s = @{}; $o116m = $null
if (Test-Path $o116p) {
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $o116z = [System.IO.Compression.ZipFile]::OpenRead($o116p)
  try {
    foreach ($e in $o116z.Entries) {
      $o116n += $e.FullName
      $o116s[$e.FullName] = [int64]$e.Length
      if ($e.FullName -eq "manifest.json") {
        $o116r = New-Object System.IO.StreamReader($e.Open(), [System.Text.Encoding]::UTF8)
        try { $o116m = $o116r.ReadToEnd() | ConvertFrom-Json } finally { $o116r.Dispose() }
      }
    }
  } finally { $o116z.Dispose() }
}
$o116f = @(); $o116q = $null
if ($null -ne $o116m) { $o116f = @($o116m.files); $o116q = $o116m.parameters }
$o116sizes = $true
foreach ($f in $o116f) { if (-not ($o116s.ContainsKey($f.name) -and ($o116s[$f.name] -eq [int64]$f.bytes) -and (([string]$f.sha256).Length -eq 64))) { $o116sizes = $false } }
$o116need = @("gerber/copper_l1.gbr", "gerber/copper_l2.gbr", "gerber/profile.gbr", "assembly/bom.csv", "assembly/pick_place.csv")
$orderpcbSaved = @(
  (($o116n.Count -ge 12) -and ($o116n[$o116n.Count - 1] -eq "manifest.json")),
  (($o116f.Count -eq ($o116n.Count - 1)) -and $o116sizes),
  ((@($o116need | Where-Object { $o116n -notcontains $_ }).Count -eq 0) -and (@($o116n | Where-Object { $_.EndsWith(".drl") }).Count -ge 1)),
  (($null -ne $o116q) -and ($o116q.copper_layers -eq 2) -and ([double]$o116q.board_width_mm -eq 40.0) -and ([double]$o116q.board_height_mm -eq 30.0)),
  (($null -ne $o116m) -and ($o116m.schema -eq 1) -and ($o116m.quantity -eq 5) -and ($o116m.board -eq "Demo.PcbDoc") -and ($o116m.project -eq "Demo")),
  (($null -ne $o116q) -and ($null -ne $o116q.min_track_width_mm) -and ($null -ne $o116q.min_hole_mm) -and ($o116q.holes -ge 2)),
  (($null -ne $o116m) -and ($o116m.bom_source -eq "schematic"))
)
$q116Ok = (@($orderpcbSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($orderpcbSaved.Count -eq 7) -and ($uq116.ok -eq $true) -and ($uq116.steps_done -eq $uq116.steps_total)
$sheetsOk = $sheetsOk -and $q116Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q116Ok'
Write-Host "Q-116 orderpcb $orderpcbSaved"
# QUEUE Q-288: ordervariant - the variant Without R1 in the order package and in the Gerber files of the File menu: the
# paste file has the other pads of the board and not the two of R1, copper and mask have them, no R1 in pick-and-place
$uq288 = Read-Json (Join-Path $Out "ui_script_ordervariant.json")
$v288d = Join-Path (Join-Path $Out "sample_ordervariant") "Project Outputs for Demo"
$v288p = Join-Path (Join-Path $v288d "Order") "Demo_Demo.zip"
$v288z = @{}
if (Test-Path $v288p) {
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $v288a = [System.IO.Compression.ZipFile]::OpenRead($v288p)
  try {
    foreach ($e in $v288a.Entries) {
      $v288r = New-Object System.IO.StreamReader($e.Open(), [System.Text.Encoding]::UTF8)
      try { $v288z[$e.FullName] = $v288r.ReadToEnd() } finally { $v288r.Dispose() }
    }
  } finally { $v288a.Dispose() }
}
function Get-Q288Count([string]$text) { (@("X14478000Y15240000D03*", "X16002000Y15240000D03*", "X6400000Y6600000D03*") | ForEach-Object { ([regex]::Matches($text, [regex]::Escape($_))).Count }) -join "," }
function Get-Q288File([string]$name) { $p = Join-Path (Join-Path $v288d "Gerber") $name; if (Test-Path $p) { [System.IO.File]::ReadAllText($p) } else { "" } }
$v288pnp = [string]$v288z["assembly/pick_place.csv"]
$ordervariantSaved = @(
  ((Get-Q288Count ([string]$v288z["gerber/paste_top.gbr"])) -eq "0,0,1"),
  (((Get-Q288Count ([string]$v288z["gerber/copper_l1.gbr"])) -eq "1,1,1") -and ((Get-Q288Count ([string]$v288z["gerber/mask_top.gbr"])) -eq "1,1,1")),
  ($v288pnp.Contains("Designator") -and (-not $v288pnp.Contains("R1"))),
  (((Get-Q288Count (Get-Q288File "paste_top.gbr")) -eq "0,0,1") -and ((Get-Q288Count (Get-Q288File "copper_l1.gbr")) -eq "1,1,1"))
)
$q288Ok = (@($ordervariantSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($ordervariantSaved.Count -eq 4) -and ($uq288.ok -eq $true) -and ($uq288.steps_done -eq $uq288.steps_total)
$sheetsOk = $sheetsOk -and $q288Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q288Ok'
Write-Host "Q-288 ordervariant $ordervariantSaved"
# QUEUE Q-494: variants - Manage Variants took Without R1 out of the project file and wrote Lite copy (R1 with the Comment
# 47k) in front of Lite (without R1); the lines before the variants and the variant with an alternate part stayed
$uq494 = Read-Json (Join-Path $Out "ui_script_variants.json")
$v494 = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_variants") "Demo.PrjPcb"))
$v494o = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_ordervariant") "Demo.PrjPcb"))
function Get-Q494Head([string]$t) { $t.Substring(0, [Math]::Max(0, $t.IndexOf("[ProjectVariant1]"))) }
function Get-Q494Tail([string]$t, [string]$from) { $i = $t.IndexOf($from); if ($i -lt 0) { "" } else { $t.Substring($i + $from.Length) } }
function Get-Q494Section([string]$name, [string]$kind) { "UniqueId=ID`r`nDescription=$name`r`nAllowFabrication=0`r`nParameterCount=0`r`nVariationCount=1`r`nVariation1=Designator=R1|UniqueId=\CHILDSHT\ABCDEFGH|Kind=$kind`r`n" }
$v494t = [regex]::Replace((Get-Q494Tail $v494 "[ProjectVariant1]"), "UniqueId=[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}\r", "UniqueId=ID`r")
$v494w = (Get-Q494Tail $v494o "[ProjectVariant2]") + "[ProjectVariant2]`r`n" + (Get-Q494Section "Lite copy" "0|AlternatePart=47k") + "ParamVariation1=ParameterName=Comment|VariantValue=47k`r`nParamDesignator1=R1`r`nParamVariationCount=1`r`n" + "[ProjectVariant3]`r`n" + (Get-Q494Section "Lite" "1|AlternatePart=") + "ParamVariationCount=0`r`n"
$variantsSaved = @(
  (((Get-Q494Head $v494).Length -gt 0) -and ((Get-Q494Head $v494) -ceq (Get-Q494Head $v494o))),
  ($v494t -ceq $v494w)
)
$q494Ok = (@($variantsSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($variantsSaved.Count -eq 2) -and ($uq494.ok -eq $true) -and ($uq494.steps_done -eq $uq494.steps_total)
$sheetsOk = $sheetsOk -and $q494Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q494Ok'
Write-Host "Q-494 variants $variantsSaved"
# QUEUE Q-050: PCB -> schematic. backsync - Design > Update Schematics took the board's designator (R7), comment (4k7)
# and footprint (R0603; the sheet had been changed to R0805) into Child.SchDoc: the saved sheet has all three and the
# saved board its comment. showdiff - decisions in opposite directions from ONE change order: the saved sheet has the
# board's footprint again, the saved board the sheet's comment again; the differences report names both comparison
# types and both directions. complinks - the link removed and written again by Component Links is in the saved board
$uq50b = Read-Json (Join-Path $Out "ui_script_backsync.json")
$uq50s = Read-Json (Join-Path $Out "ui_script_showdiff.json")
$uq50c = Read-Json (Join-Path $Out "ui_script_complinks.json")
function Get-Q50Text([string]$dir, [string]$file) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out $dir) $file))) }
function Get-Q50Count([string]$text, [string]$what) { ([regex]::Matches($text, [regex]::Escape($what))).Count }
$b50s = Get-Q50Text "sample_backsync" "Child.SchDoc"; $b50p = Get-Q50Text "sample_backsync" "Demo.PcbDoc"
$backsyncSaved = @(((Get-Q50Count $b50s "|Text=R7|") -eq 1), ((Get-Q50Count $b50s "|Text=4k7|") -eq 1), (((Get-Q50Count $b50s "|ModelName=R0603|") -eq 1) -and (-not $b50s.Contains("R0805"))), ((Get-Q50Count $b50p "4k7") -eq 1))
$s50s = Get-Q50Text "sample_showdiff" "Child.SchDoc"; $s50p = Get-Q50Text "sample_showdiff" "Demo.PcbDoc"
$s50r = [System.IO.File]::ReadAllText((Join-Path (Join-Path (Join-Path $Out "sample_showdiff") "Project Outputs for Demo") "Differences Report - Demo.html"), [System.Text.Encoding]::UTF8)
$showdiffSaved = @((((Get-Q50Count $s50s "|ModelName=R0603|") -eq 1) -and (-not $s50s.Contains("R0805"))), ((-not $s50p.Contains("4k7")) -and ((Get-Q50Count $s50p "10k") -eq 1)), ($s50r.Contains("Different Footprints (1)") -and $s50r.Contains("Different Comments (1)")), ($s50r.Contains("update Demo.PcbDoc") -and $s50r.Contains("update Top.SchDoc")))
$complinksSaved = @(((Get-Q50Count (Get-Q50Text "sample_complinks" "Demo.PcbDoc") "|SOURCEUNIQUEID=\CHILDSHT\ABCDEFGH|") -eq 1))
$q050Scripts = (@($uq50b, $uq50s, $uq50c) | Where-Object { -not (($_.ok -eq $true) -and ($_.steps_done -eq $_.steps_total)) }).Count -eq 0
$q050Ok = $q050Scripts -and (@($backsyncSaved + $showdiffSaved + $complinksSaved | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q050Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q050Ok'
Write-Host "Q-050 backsync $($uq50b.steps_done)/$($uq50b.steps_total) $backsyncSaved showdiff $($uq50s.steps_done)/$($uq50s.steps_total) $showdiffSaved complinks $($uq50c.steps_done)/$($uq50c.steps_total) $complinksSaved"
# QUEUE Q-104: Project Options > Comparator / ECO Generation wrote the two levels into the project file (every other
# key untouched), nothing else of the sample was saved by the script
$uq104 = Read-Json (Join-Path $Out "ui_script_syncopts.json")
$p104 = Get-Q50Text "sample_syncopts" "Demo.PrjPcb"
$syncoptsSaved = @(((Get-Q50Count $p104 "[Difference Levels]`r`nType16=0`r`n") -eq 1), ((Get-Q50Count $p104 "[Modification Levels]`r`nType9=0`r`n") -eq 1), ((Get-Q50Count $p104 "Type") -eq 2))
$q104Ok = ($uq104.ok -eq $true) -and ($uq104.steps_done -eq $uq104.steps_total) -and (@($syncoptsSaved | Where-Object { $_ -ne $true }).Count -eq 0)
$sheetsOk = $sheetsOk -and $q104Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q104Ok'
Write-Host "Q-104 syncopts $($uq104.steps_done)/$($uq104.steps_total) $syncoptsSaved"
# RUNBOOK §4g gap 13: the dock layout survives a restart – two runs with their own config folder
$sampleLy = Join-Path $Out "sample_layout"
$lyCfg = Join-Path $Out "layout_cfg"
$ulsF = Join-Path $Out "ui_script_layoutsave.json"
$lySaved = Test-Path (Join-Path $lyCfg "layout.json")
$ullF = Join-Path $Out "ui_script_layoutload.json"
$uls = Read-Json $ulsF
$ull = Read-Json $ullF
# QUEUE Q-019: the stored window geometry = the size run 1 resized to (1100 x 700 logical points); run 2 started with it
$lyWin = $false
if ($lySaved) {
    $lyJson = Read-Json (Join-Path $lyCfg "layout.json")
    if ($lyJson -and $lyJson.window) { $lyWin = ([Math]::Abs([double]$lyJson.window.w - 1100) -le 2) -and ([Math]::Abs([double]$lyJson.window.h - 700) -le 2) }
}
Write-Host "Q-019 layout window $lyWin"
$sheetsOk = $sheetsOk -and $lySaved -and $lyWin -and ($uls.ok -eq $true) -and ($uls.steps_done -eq $uls.steps_total) -and ($ull.ok -eq $true) -and ($ull.steps_done -eq $ull.steps_total); Note-Sheets 'install_test.ps1:2164 $sheetsOk = $sheetsOk -and $lySaved -and $lyWin -and ($uls.ok -eq $true) -and ($uls.steps_done -eq $uls.steps_'
# RUNBOOK §4g gap 8e slice 3: a placed dimension copied (Ctrl+C / Ctrl+V, Edit › Paste), the menu copy cut and pasted
# again, saved – 3 Dimensions6 records
$sampleDc = Join-Path $Out "sample_dimclip"
$udcF = Join-Path $Out "ui_script_dimclip.json"
$udc = Read-Json $udcF
$dcText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleDc "Demo.PcbDoc")))
$dcDims = ([regex]::Matches($dcText, [regex]::Escape("|DIMENSIONKIND="))).Count
$sheetsOk = $sheetsOk -and ($udc.ok -eq $true) -and ($udc.steps_done -eq $udc.steps_total) -and ($dcDims -eq 3); Note-Sheets 'install_test.ps1:2172 $sheetsOk = $sheetsOk -and ($udc.ok -eq $true) -and ($udc.steps_done -eq $udc.steps_total) -and ($dcDims -eq 3'
# QUEUE Q-024: Properties edits a placed (saved) dimension – Text Height 1.5 mm, Unit Mils (suffix mil) – saved in its record
$sampleDp = Join-Path $Out "sample_dimprops"
$udpF = Join-Path $Out "ui_script_dimprops.json"
$udp = Read-Json $udpF
$dpText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleDp "Demo.PcbDoc")))
$dpDims = ([regex]::Matches($dpText, [regex]::Escape("|DIMENSIONKIND="))).Count
$dimpropsOk = ($dpDims -eq 1) -and $dpText.Contains("|TEXTHEIGHT=59.0551mil|") -and $dpText.Contains("|TEXTDIMENSIONUNIT=Mils|") -and $dpText.Contains("|TEXTSUFFIX=mil|")
Write-Host "Q-024 dimprops $dimpropsOk"
$sheetsOk = $sheetsOk -and ($udp.ok -eq $true) -and ($udp.steps_done -eq $udp.steps_total) -and $dimpropsOk; Note-Sheets 'install_test.ps1:2181 $sheetsOk = $sheetsOk -and ($udp.ok -eq $true) -and ($udp.steps_done -eq $udp.steps_total) -and $dimpropsOk'
# QUEUE Q-076: the associative dimension followed pad A2 (reference 843.3071 mil, still Pad), a free one placed with
# numpad + / Shift+Space and turned to 0° in Properties – 3 Dimensions6 records, all on Mechanical 1 at 0°
$sampleDf = Join-Path $Out "sample_dimfollow"
$udfF = Join-Path $Out "ui_script_dimfollow.json"
$udf = Read-Json $udfF
$dfText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $sampleDf "Dimensions") "Dimensions.PcbDoc")))
$dfDims = ([regex]::Matches($dfText, [regex]::Escape("|DIMENSIONKIND="))).Count
$dfMech = ([regex]::Matches($dfText, [regex]::Escape("|DIMENSIONLAYER=MECHANICAL1|"))).Count
$dfZero = ([regex]::Matches($dfText, [regex]::Escape("|ANGLE= 0.00000000000000E+0000"))).Count
$dimfollowOk = ($dfDims -eq 3) -and $dfText.Contains("|REFERENCE1OBJECTSTRING=Pad|REFERENCE1POINTX=843.3071mil|") -and ($dfMech -eq 3) -and ($dfZero -eq 3)
Write-Host "Q-076 dimfollow $dimfollowOk"
$sheetsOk = $sheetsOk -and ($udf.ok -eq $true) -and ($udf.steps_done -eq $udf.steps_total) -and $dimfollowOk; Note-Sheets 'install_test.ps1:2193 $sheetsOk = $sheetsOk -and ($udf.ok -eq $true) -and ($udf.steps_done -eq $udf.steps_total) -and $dimfollowOk'
# QUEUE Q-092: the compile mask placed over R1 was saved active - one record 211 on Child.SchDoc, no collapsed key
$ucm = Read-Json (Join-Path $Out "ui_script_compilemask.json")
$cmText = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_compilemask") "Child.SchDoc") "FileHeader"))
$cmMasks = ([regex]::Matches($cmText, [regex]::Escape("|RECORD=211|"))).Count
$compilemaskOk = ($cmMasks -eq 1) -and (-not $cmText.Contains("Collapsed=")) -and ($ucm.ok -eq $true) -and ($ucm.steps_done -eq $ucm.steps_total)
Write-Host "Q-092 compilemask $compilemaskOk"
$sheetsOk = $sheetsOk -and $compilemaskOk; Note-Sheets 'install_test.ps1:2200 $sheetsOk = $sheetsOk -and $compilemaskOk'
# QUEUE Q-119: the mask placed collapsed from the paused tool, expanded, resized / turned / mirrored and undone - saved
# as one active record 211 with the factory fill colour
$ucm2 = Read-Json (Join-Path $Out "ui_script_compilemask2.json")
$cm2Text = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_compilemask2") "Child.SchDoc") "FileHeader"))
$cm2Masks = ([regex]::Matches($cm2Text, [regex]::Escape("|RECORD=211|"))).Count
$compilemask2Ok = ($cm2Masks -eq 1) -and (-not $cm2Text.Contains("Collapsed=")) -and $cm2Text.Contains("|AreaColor=16448250") -and $cm2Text.Contains("|LineWidth=2") -and ($ucm2.ok -eq $true) -and ($ucm2.steps_done -eq $ucm2.steps_total)
Write-Host "Q-119 compilemask2 $compilemask2Ok"
$sheetsOk = $sheetsOk -and $compilemask2Ok; Note-Sheets 'install_test.ps1:2208 $sheetsOk = $sheetsOk -and $compilemask2Ok'
# QUEUE Q-122: q122smd - the courtyard of a component without 3D body is its Component Clearance body; Interactive
# Routing leaves / enters SMD pads by the stubs SMD To Corner + SMD Entry allow; the saved board keeps the courtyard
# layer type and holds the routed STUB tracks (stub, route, stub: 3 or more on the top layer)
$uq122 = Read-Json (Join-Path $Out "ui_script_q122smd.json")
$q122P = Join-Path (Join-Path (Join-Path $Out "sample_q122smd") "Courtyard") "Courtyard.PcbDoc"
$q122B = if (Test-Path $q122P) { [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q122P "Board6/Data")) } else { "" }
$q122T = if (Test-Path $q122P) { Get-CfbStream $q122P "Tracks6/Data" } else { [byte[]]@() }
$q122N = 0; $q122I = 0
while ($q122I + 10 -le $q122T.Length) {
    $q122L = [System.BitConverter]::ToUInt32($q122T, $q122I + 1)
    if ($q122T[$q122I] -eq 4 -and $q122T[$q122I + 5] -eq 1 -and [System.BitConverter]::ToUInt16($q122T, $q122I + 8) -eq 6) { $q122N++ }
    $q122I += 5 + $q122L
}
$q122Ok = (([regex]::Matches($q122B, "\|LAYER71MECHKIND=CourtyardTop")).Count -eq 1) -and ($q122N -ge 3) -and ($uq122.ok -eq $true) -and ($uq122.steps_done -eq $uq122.steps_total)
Write-Host "Q-122 q122smd $q122Ok $($uq122.steps_done) / $($uq122.steps_total) stub tracks $q122N"
$sheetsOk = $sheetsOk -and $q122Ok; Note-Sheets 'install_test.ps1:2224 $sheetsOk = $sheetsOk -and $q122Ok'
# QUEUE Q-132: rename - Start page / About say Tracetium with the T mark; the previous name's settings were taken over
# once: the recent list copied into rename_cfg with the marker file, the old folder unchanged
$urn = Read-Json (Join-Path $Out "ui_script_rename.json")
$rnCfg = Join-Path $Out "rename_cfg"
$rnCopy = if (Test-Path (Join-Path $rnCfg "recent_projects.txt")) { Get-Content -Raw (Join-Path $rnCfg "recent_projects.txt") } else { "" }
$rnOld = (Get-Content -Raw (Join-Path (Join-Path $Out "rename_old") "recent_projects.txt")).Trim()
$renameOk = $rnCopy.Contains("TakenOver.PrjPcb") -and (Test-Path (Join-Path $rnCfg "migrated_from_previous_name.txt")) -and ($rnOld -eq "/taken-over/TakenOver.PrjPcb") -and ($urn.ok -eq $true) -and ($urn.steps_done -eq $urn.steps_total)
Write-Host "Q-132 rename $renameOk"
$sheetsOk = $sheetsOk -and $renameOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $renameOk'
# QUEUE Q-139 / D-069: test windows never take the focus - nofocus: not the foreground window at start and end, real
# OS input (posted window messages here, XTest on Linux) at File dropped (pointer events counted), the File menu
# stayed closed until the script's own click opened it; and no test window became the foreground window during ANY
# step of this test (Invoke-App watches it every 250 ms)
$unf = Read-Json (Join-Path $Out "ui_script_nofocus.json")
$nfDrop = "$(($unf.steps | Where-Object { $_.path -like 'the real pointer events were dropped*' } | Select-Object -First 1).detail)"
$nofocusOk = ($unf.ok -eq $true) -and ($unf.steps_done -eq $unf.steps_total) -and $nfDrop.Contains("dropped OS input: pointer") -and ($script:focusSteals.Count -eq 0)
Write-Host "Q-139 nofocus $nofocusOk $($unf.steps_done) / $($unf.steps_total) $nfDrop; focus taken by test windows: $($script:focusSteals.Count) $($script:focusSteals -join ', ')"
$sheetsOk = $sheetsOk -and $nofocusOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $nofocusOk'
# QUEUE Q-123: connpref1 / connpref2 - the connection-line options of View Configuration kept in the config folder
# (connections.json: All Connections in Single Layer Mode, #FF0000) and seen again by the second process; Edit Net >
# Connection Color #00FF00 saved in DP_P's Nets6 record (0x00BBGGRR = 65280)
$ucp1 = Read-Json (Join-Path $Out "ui_script_connpref1.json")
$ucp2 = Read-Json (Join-Path $Out "ui_script_connpref2.json")
$cpOpts = Read-Json (Join-Path $Out "connpref_after1.json")
$cpNets = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_connpref") "Demo.PcbDoc") "Nets6/Data"))
$cpRec = @($cpNets -split [char]0 | Where-Object { $_.Contains("|NAME=DP_P|") })
$cpColour = ($cpRec.Count -eq 1) -and ($cpRec[0] -match "\|COLOR=65280(\||$)")
$connprefOk = $cpColour -and ($cpOpts.all_connections_single -eq $true) -and ((@($cpOpts.connection_color) -join ",") -eq "255,0,0") -and ($ucp1.ok -eq $true) -and ($ucp1.steps_done -eq $ucp1.steps_total) -and ($ucp2.ok -eq $true) -and ($ucp2.steps_done -eq $ucp2.steps_total)
Write-Host "Q-123 connpref $connprefOk $($ucp1.steps_done) / $($ucp1.steps_total) $($ucp2.steps_done) / $($ucp2.steps_total)"
$sheetsOk = $sheetsOk -and $connprefOk; Note-Sheets 'install_test.ps1:2220 $sheetsOk = $sheetsOk -and $connprefOk'
# QUEUE Q-124: q124filter - Find Similar takes pours only on the active layer (0 on top, 1 on bottom), Mask draws the
# board in one grey, the Filter panel's reference query / unknown keyword / History / Query Helper, the Messages panel
# scrolled to its newest row (every check is a step of the script)
$uq124 = Read-Json (Join-Path $Out "ui_script_q124filter.json")
$q124Ok = ($uq124.ok -eq $true) -and ($uq124.steps_done -eq $uq124.steps_total)
Write-Host "Q-124 q124filter $q124Ok $($uq124.steps_done) / $($uq124.steps_total)"
$sheetsOk = $sheetsOk -and $q124Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q124Ok'
# QUEUE Q-097: Send To Back Of through the overlap chooser - the rectangle over R1 was saved directly before the part
$udo = Read-Json (Join-Path $Out "ui_script_drawof.json")
$doText = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_drawof") "Child.SchDoc") "FileHeader"))
$doRecs = $doText -split [regex]::Escape("|RECORD=")
$doRect = @(); $doComp = @()
for ($i = 0; $i -lt $doRecs.Count; $i++) {
    if ($doRecs[$i].StartsWith("14|") -and $doRecs[$i].Contains("|Location.X=260|Location.Y=240|Corner.X=340|Corner.Y=360|")) { $doRect += $i }
    if ($doRecs[$i].StartsWith("1|")) { $doComp += $i }
}
$drawofOk = ($doRect.Count -eq 1) -and ($doComp.Count -eq 1) -and (($doRect[0] + 1) -eq $doComp[0]) -and ($udo.ok -eq $true) -and ($udo.steps_done -eq $udo.steps_total)
Write-Host "Q-097 drawof $drawofOk"
$sheetsOk = $sheetsOk -and $drawofOk; Note-Sheets 'install_test.ps1:2254 $sheetsOk = $sheetsOk -and $drawofOk'
# QUEUE Q-101: Polygon Pour Manager - New Polygon from > Selected Polygon (two pours saved) and New Polygon Class POURS
$upm2 = Read-Json (Join-Path $Out "ui_script_pourmgr2.json")
$pm2Doc = Join-Path (Join-Path $Out "sample_pourmgr2") "Demo.PcbDoc"
$pm2Cls = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $pm2Doc "Classes6/Data"))
$pm2Pol = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $pm2Doc "Polygons6/Data"))
$pm2Pours = ([regex]::Matches($pm2Pol, [regex]::Escape("|POLYGONTYPE="))).Count
$pourmgr2Ok = $pm2Cls.Contains("|NAME=POURS|KIND=7|SUPERCLASS=FALSE|M0=") -and ($pm2Pours -eq 2) -and ($upm2.ok -eq $true) -and ($upm2.steps_done -eq $upm2.steps_total)
Write-Host "Q-101 pourmgr2 $pourmgr2Ok"
$sheetsOk = $sheetsOk -and $pourmgr2Ok; Note-Sheets 'install_test.ps1:2263 $sheetsOk = $sheetsOk -and $pourmgr2Ok'
# QUEUE Q-102: rq2 - no track of 1 ... 5 file units (no corner jog of Place > Line), an arc in a new Arcs6 storage
# (Hugging Style Rounded), SIG's net record with LOOPREMOVAL=FALSE (Edit Net)
$urq2 = Read-Json (Join-Path $Out "ui_script_rq2.json")
$rq2Doc = Join-Path (Join-Path $Out "sample_rq2") "Demo.PcbDoc"
$rq2Tr = Get-CfbStream $rq2Doc "Tracks6/Data"
$rq2Jogs = 0; $rq2I = 0
while ($rq2I + 5 -le $rq2Tr.Length) {
    $rq2N = [System.BitConverter]::ToUInt32($rq2Tr, $rq2I + 1)
    if ($rq2N -ge 29 -and ($rq2I + 5 + 29) -le $rq2Tr.Length) {
        $rq2X1 = [System.BitConverter]::ToInt32($rq2Tr, $rq2I + 5 + 13); $rq2Y1 = [System.BitConverter]::ToInt32($rq2Tr, $rq2I + 5 + 17)
        $rq2X2 = [System.BitConverter]::ToInt32($rq2Tr, $rq2I + 5 + 21); $rq2Y2 = [System.BitConverter]::ToInt32($rq2Tr, $rq2I + 5 + 25)
        $rq2L = [Math]::Abs($rq2X2 - $rq2X1) + [Math]::Abs($rq2Y2 - $rq2Y1)
        if ($rq2L -gt 0 -and $rq2L -le 5) { $rq2Jogs++ }
    }
    $rq2I += 5 + $rq2N
}
$rq2Text = [System.Text.Encoding]::Unicode.GetString([System.IO.File]::ReadAllBytes($rq2Doc))
$rq2Nets = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $rq2Doc "Nets6/Data"))
$rq2Loops = $rq2Nets -match "NAME=SIG\|[^\x00]*LOOPREMOVAL=FALSE"
$rq2Ok = ($rq2Jogs -eq 0) -and $rq2Text.Contains("Arcs6") -and (-not $q42Fresh.Contains("Arcs6")) -and $rq2Loops -and ($urq2.ok -eq $true) -and ($urq2.steps_done -eq $urq2.steps_total)
Write-Host "Q-102 rq2 $rq2Ok jogs $rq2Jogs loops $rq2Loops"
$sheetsOk = $sheetsOk -and $rq2Ok; Note-Sheets 'install_test.ps1:2285 $sheetsOk = $sheetsOk -and $rq2Ok'
# QUEUE Q-129: q129 - Hugging Style while dragging: the dragged SIG corners (Rounded) and the DP_P route pushed by the
# SIG via (Mixed: arcs centred on the via) saved as arcs - at least 3 Arcs6 records; the DP_P route ended at P2 by
# Automatically Terminate Routing (on by default)
$uq129 = Read-Json (Join-Path $Out "ui_script_q129.json")
$q129A = Get-CfbStream (Join-Path (Join-Path $Out "sample_q129") "Demo.PcbDoc") "Arcs6/Data"
if ($null -eq $q129A) { $q129A = [byte[]]@() }
$q129N = 0; $q129I = 0
while ($q129I + 5 -le $q129A.Length) {
    $q129N++
    $q129I += 5 + [System.BitConverter]::ToUInt32($q129A, $q129I + 1)
}
$q129Ok = ($q129N -ge 3) -and ($uq129.ok -eq $true) -and ($uq129.steps_done -eq $uq129.steps_total)
Write-Host "Q-129 q129 $q129Ok $($uq129.steps_done) / $($uq129.steps_total) arcs $q129N"
$sheetsOk = $sheetsOk -and $q129Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q129Ok'
# QUEUE Q-126: q126 - Modify Board Shape in 90 degree with arc: the saved board record has an arc vertex (KIND<n>=1);
# the 45 degree hatched pour exploded into tracks and free regions: at least 30 Tracks6 and 3 to 60 Regions6 records saved
# (R-Q-126: the solid border copper is no longer sliced into ~115 pieces - the old minimum of 100 asserted that defect)
$uq126 = Read-Json (Join-Path $Out "ui_script_q126.json")
$q126Doc = Join-Path (Join-Path $Out "sample_q126") "Demo.PcbDoc"
$q126Arc = [regex]::IsMatch([System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $q126Doc "Board6/Data")), '\|KIND\d+=1\|')
$q126Counts = @()
foreach ($q126St in @("Tracks6/Data", "Regions6/Data")) {
    $q126A = Get-CfbStream $q126Doc $q126St
    if ($null -eq $q126A) { $q126A = [byte[]]@() }
    $q126N = 0; $q126I = 0
    while ($q126I + 5 -le $q126A.Length) {
        $q126N++
        $q126I += 5 + [System.BitConverter]::ToUInt32($q126A, $q126I + 1)
    }
    $q126Counts += $q126N
}
$q126Ok = $q126Arc -and ($q126Counts[0] -ge 30) -and ($q126Counts[1] -ge 3) -and ($q126Counts[1] -le 60) -and ($uq126.ok -eq $true) -and ($uq126.steps_done -eq $uq126.steps_total)
Write-Host "Q-126 q126 $q126Ok $($uq126.steps_done) / $($uq126.steps_total) arc $q126Arc tracks $($q126Counts[0]) regions $($q126Counts[1])"
$sheetsOk = $sheetsOk -and $q126Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q126Ok'
# QUEUE Q-136: q136 - the saved board record holds three vertical guides: placed at x = 20 mm, pasted at 30 mm, the
# duplicate cut and pasted again at 35 mm; no fourth
$uq136 = Read-Json (Join-Path $Out "ui_script_q136.json")
$q136Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q136") "Demo.PcbDoc") "Board6/Data"))
$q136Saved = $true
foreach ($q136n in @("|GU0_X1=787.4016mil|GU0_Y1=-99999mil|GU0_X2=787.4016mil|GU0_Y2=99999mil|", "|GU1_X1=1181.1024mil|GU1_Y1=-99999mil|GU1_X2=1181.1024mil|GU1_Y2=99999mil|", "|GU2_X1=1377.9528mil|GU2_Y1=-99999mil|GU2_X2=1377.9528mil|GU2_Y2=99999mil|")) { $q136Saved = $q136Saved -and $q136Board.Contains($q136n) }
$q136Saved = $q136Saved -and (-not $q136Board.Contains("|GU3_"))
$q136Ok = $q136Saved -and ($uq136.ok -eq $true) -and ($uq136.steps_done -eq $uq136.steps_total)
Write-Host "Q-136 q136 $q136Ok $($uq136.steps_done) / $($uq136.steps_total) $q136Saved"
$sheetsOk = $sheetsOk -and $q136Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q136Ok'
# QUEUE Q-144 (P-pcb-0512): q144 - the saved board holds the free tracks of the sample track's shape (dx 370 mil,
# horizontal) at (630,600) mil (the original) and ~(1115,1200) mil (the cut copy pasted again with its reference point on
# the cursor), none at ~(920,980) mil (the first paste, cut)
$uq144 = Read-Json (Join-Path $Out "ui_script_q144.json")
$q144Bytes = [System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_q144") "Demo.PcbDoc"))
$q144Set = New-Object System.Collections.Generic.HashSet[string]
for ($i = 0; $i -le $q144Bytes.Length - 16; $i++) {
  $x1 = [BitConverter]::ToInt32($q144Bytes, $i); $y1 = [BitConverter]::ToInt32($q144Bytes, $i + 4)
  $x2 = [BitConverter]::ToInt32($q144Bytes, $i + 8); $y2 = [BitConverter]::ToInt32($q144Bytes, $i + 12)
  if (($x2 - $x1 -eq 3700000) -and ($y1 -eq $y2) -and ($y1 -gt 0) -and ($y1 -lt 200000000)) { [void]$q144Set.Add("$x1,$y1") }
}
$q144T = @($q144Set | ForEach-Object { $p = $_ -split ","; ,@([math]::Round([int]$p[0] / 10000), [math]::Round([int]$p[1] / 10000)) })
function Get-Q144Near($x, $y) { @($q144T | Where-Object { ([math]::Abs($_[0] - $x) -le 6) -and ([math]::Abs($_[1] - $y) -le 6) }).Count }
$q144Saved = @($q144T.Count, (Get-Q144Near 630 600), (Get-Q144Near 1115 1200), (Get-Q144Near 920 980))
$q144Ok = ($q144Saved[0] -eq 2) -and ($q144Saved[1] -eq 1) -and ($q144Saved[2] -eq 1) -and ($q144Saved[3] -eq 0) -and ($uq144.ok -eq $true) -and ($uq144.steps_done -eq $uq144.steps_total)
Write-Host "Q-144 q144 $q144Ok $($uq144.steps_done) / $($uq144.steps_total) $($q144Saved -join ',')"
$sheetsOk = $sheetsOk -and $q144Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q144Ok'
# QUEUE Q-479: copyref - the saved track records (1e-4 mil): the original track, the copy turned by Space and then cut is
# gone from its first place, the pasted cut stands flipped by L on the bottom layer (32) at the exact end points
$ucref = Read-Json (Join-Path $Out "ui_script_copyref.json")
$crBytes = Get-CfbStream (Join-Path (Join-Path $Out "sample_copyref") "Demo.PcbDoc") "Tracks6/Data"
function Get-CopyRefLayers($x1, $y1, $x2, $y2) {
  $found = @()
  for ($i = 13; $i -le $crBytes.Length - 16; $i++) {
    if (([BitConverter]::ToInt32($crBytes, $i) -eq $x1) -and ([BitConverter]::ToInt32($crBytes, $i + 4) -eq $y1) -and ([BitConverter]::ToInt32($crBytes, $i + 8) -eq $x2) -and ([BitConverter]::ToInt32($crBytes, $i + 12) -eq $y2)) { $found += $crBytes[$i - 13] }
  }
  $found -join ","
}
$crSaved = @((Get-CopyRefLayers 6300000 6000000 10000000 6000000), (Get-CopyRefLayers 13795276 6300000 13795276 10000000), (Get-CopyRefLayers 10929134 10237008 10929134 13937008)) -join ";"
$copyrefOk = ($crSaved -eq "1;32;") -and ($ucref.ok -eq $true) -and ($ucref.steps_done -eq $ucref.steps_total)
Write-Host "Q-479 copyref $copyrefOk $($ucref.steps_done) / $($ucref.steps_total) $crSaved"
$sheetsOk = $sheetsOk -and $copyrefOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $copyrefOk'
# QUEUE Q-145 (P-pcb-0435): q145 - Measure Distance (result window, clipboard, overlay cleared by Shift+C, Ctrl+M) is
# checked by the ui-script itself; nothing is saved
$uq145 = Read-Json (Join-Path $Out "ui_script_q145.json")
$q145Ok = ($uq145.ok -eq $true) -and ($uq145.steps_done -eq $uq145.steps_total)
Write-Host "Q-145 q145 $q145Ok $($uq145.steps_done) / $($uq145.steps_total)"
$sheetsOk = $sheetsOk -and $q145Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q145Ok'
# QUEUE Q-118 (R5 DFM check phase 1): dfm - Tools > DFM Check... against a bundled maker profile (window, findings in
# Messages, markers, jump, reset) is checked by the ui-script itself; the check is offline and saves nothing
$uq118 = Read-Json (Join-Path $Out "ui_script_dfm.json")
$q118Ok = ($uq118.ok -eq $true) -and ($uq118.steps_done -eq $uq118.steps_total)
Write-Host "Q-118 dfm $q118Ok $($uq118.steps_done) / $($uq118.steps_total)"
$sheetsOk = $sheetsOk -and $q118Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q118Ok'
# QUEUE Q-151: dfmfiles - Tools > DFM Check... on the board's fabrication files (Gerber / drill / job files read back)
# is checked by the ui-script itself; the report page it wrote names the folder of files, the result and the checks
$uq151 = Read-Json (Join-Path $Out "ui_script_dfmfiles.json")
$q151p = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_dfmfiles") "Violations") "Project Outputs for Violations") "DFM Check - Violations.html"
$q151t = ""
if (Test-Path $q151p) { $q151t = [System.IO.File]::ReadAllText($q151p, [System.Text.Encoding]::UTF8) }
$q151links = ([regex]::Matches($q151t, [regex]::Escape("tracetium://Violations.PcbDoc?at="))).Count
$dfmfilesSaved = @(
  $q151t.Contains("<title>DFM Check " + [char]0x2013 + " Violations.PcbDoc</title>"),
  ($q151t.Contains("the fabrication files in ") -and $q151t.Contains("7 errors, 2 warnings")),
  ($q151t.Contains("not checked " + [char]0x2013 + " the files do not carry it") -and $q151t.Contains("<h2>Copper balance</h2>")),
  ($q151links -eq 9)
)
$q151Ok = (@($dfmfilesSaved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($uq151.ok -eq $true) -and ($uq151.steps_done -eq $uq151.steps_total)
Write-Host "Q-151 dfmfiles $q151Ok $($uq151.steps_done) / $($uq151.steps_total) $dfmfilesSaved"
$sheetsOk = $sheetsOk -and $q151Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q151Ok'
# QUEUE Q-357: fabview - File > Open Fabrication Files... on the files the board's Gerber output wrote (layer list, click,
# measuring, DFM check, Esc) is checked by the ui-script itself; here: the screenshot is a picture and the viewer put
# nothing beside the project (no DFM report page)
$uq357 = Read-Json (Join-Path $Out "ui_script_fabview.json")
$q357dir = Join-Path $Out "sample_fabview"
$q357png = Join-Path $q357dir "fabview.png"
$q357shot = $false
if (Test-Path $q357png) {
  $q357b = [System.IO.File]::ReadAllBytes($q357png)
  $q357shot = ($q357b.Length -gt 8) -and ($q357b[0] -eq 0x89) -and ($q357b[1] -eq 0x50) -and ($q357b[2] -eq 0x4E) -and ($q357b[3] -eq 0x47)
}
$q357out = Join-Path (Join-Path $q357dir "Violations") "Project Outputs for Violations"
$q357only = $false
if (Test-Path $q357out) { $q357only = ((@(Get-ChildItem -LiteralPath $q357out | ForEach-Object { $_.Name }) -join "|") -eq "Gerber") }
$q357Ok = $q357shot -and $q357only -and ($uq357.ok -eq $true) -and ($uq357.steps_done -eq $uq357.steps_total)
Write-Host "Q-357 fabview $q357Ok $($uq357.steps_done) / $($uq357.steps_total) screenshot $q357shot only the Gerber folder $q357only"
$sheetsOk = $sheetsOk -and $q357Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q357Ok'
# QUEUE Q-183: regionbad - the sample board with a damaged pour fill region (ring count larger than its record, patched
# once) opens and Repour All works; the ui-script checks the window, here: the patch hit exactly once
$uq183 = Read-Json (Join-Path $Out "ui_script_regionbad.json")
$q183HitsF = Join-Path $Out "patch_regionbad.txt"
$q183Hits = ""
if (Test-Path $q183HitsF) { $q183Hits = (Get-Content $q183HitsF -Raw).Trim() }
$q183Ok = ($q183Hits -eq "1") -and ($uq183.ok -eq $true) -and ($uq183.steps_done -eq $uq183.steps_total)
Write-Host "Q-183 regionbad $q183Ok $($uq183.steps_done) / $($uq183.steps_total) patch hits $q183Hits"
$sheetsOk = $sheetsOk -and $q183Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q183Ok'
# QUEUE Q-227 phase 2: unsupported - Top.SchDoc with two records patched to numbers the model has no kind for (both
# patches hit exactly once): one Messages line, two placeholders, the row jumps to the first (ui-script); the headless
# --render-inventory: sample project 0 silent / 0 placeholder (exit 0), patched sheet 2 placeholders of records 97 and
# 98 (exit 0), with the test hook 1 silent (exit 3); the reports hold numbers only (no file name)
$uq227 = Read-Json (Join-Path $Out "ui_script_unsupported.json")
$q227HitsF = Join-Path $Out "patch_unsupported.txt"
$q227Hits = ""
if (Test-Path $q227HitsF) { $q227Hits = (Get-Content $q227HitsF -Raw).Trim() }
$ri = Read-Json $riF; $riu = Read-Json $riuF; $ris = Read-Json $risF
$riuPh = (@($riu.sheets | ForEach-Object { $_.rows } | Where-Object { $_.placeholder -gt 0 } | Sort-Object record | ForEach-Object { "$($_.record)x$($_.placeholder)" }) -join " ")
$riuPaint = (@($riu.sheets | ForEach-Object { $_.paint.unsupported }) -join " ")
$riText = (Get-Content -Raw -LiteralPath $riF) + (Get-Content -Raw -LiteralPath $riuF) + (Get-Content -Raw -LiteralPath $risF)
$q227Sample = ($ri.ok -eq $true) -and ($ri.documents -ge 2) -and ($ri.silent -eq 0) -and ($ri.placeholder -eq 0) -and ($ri.objects -gt 0)
$q227Patched = ($riu.ok -eq $true) -and ($riu.silent -eq 0) -and ($riuPh -eq "97x1 98x1") -and ($riuPaint -eq "2")
$q227Silent = ($ris.ok -eq $false) -and ($ris.silent -eq 1)
$q227NoNames = -not ($riText.Contains("SchDoc") -or $riText.Contains("PrjPcb") -or $riText.Contains("sample"))
$q227Ok = ($q227Hits -eq "1 1") -and (($riCodes -join " ") -eq "0 0 3") -and $q227Sample -and $q227Patched -and $q227Silent -and $q227NoNames -and ($uq227.ok -eq $true) -and ($uq227.steps_done -eq $uq227.steps_total)
Write-Host "Q-227 unsupported $q227Ok $($uq227.steps_done) / $($uq227.steps_total) patch hits $q227Hits exit codes $($riCodes -join ' ') sample=$q227Sample patched=$q227Patched silent=$q227Silent nonames=$q227NoNames"
$sheetsOk = $sheetsOk -and $q227Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q227Ok'
# QUEUE Q-228 phase 1: linestyle - Top.SchDoc with three records turned into a dash-dot line, a dotted polyline and a
# dashed polyline (all three patches hit once): three styled lines drawn as dashes and dots, none a placeholder, the
# dash-dot line can be selected (ui-script); the Smart PDF page: the dash-dot line (3000 mil, Small) is 42 strokes of
# 0.907 mm on y = 76.2 mm with 42 discs between them - whole periods of the width class, as the reference export
$uq228 = Read-Json (Join-Path $Out "ui_script_linestyle.json")
$q228HitsF = Join-Path $Out "patch_linestyle.txt"
$q228Hits = ""
if (Test-Path $q228HitsF) { $q228Hits = (Get-Content $q228HitsF -Raw).Trim() }
$q228Pdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_linestyle") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228Strokes = 0; $q228Bad = 0; $q228Discs = 0
if (Test-Path $q228Pdf) {
    $q228Inv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228Ln in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228Pdf)) -split "\n")) {
        $q228T = $q228Ln.Split(" ")
        if ($q228Ln.EndsWith(" l S") -and ($q228T.Count -eq 7)) {
            $q228X0 = [double]::Parse($q228T[0], $q228Inv); $q228Y0 = [double]::Parse($q228T[1], $q228Inv)
            $q228X1 = [double]::Parse($q228T[3], $q228Inv); $q228Y1 = [double]::Parse($q228T[4], $q228Inv)
            if (([Math]::Abs($q228Y0 - 76.2) -lt 0.01) -and ([Math]::Abs($q228Y1 - 76.2) -lt 0.01) -and ($q228X0 -gt 152.3) -and ($q228X0 -lt 228.7)) {
                $q228Strokes++
                if ([Math]::Abs($q228X1 - $q228X0 - 0.907) -ge 0.002) { $q228Bad++ }
            }
        } elseif ($q228Ln.EndsWith(" h f") -and ($q228T.Count -eq 74)) {
            $q228Y = 0.0
            for ($q228I = 1; $q228I -lt 72; $q228I += 3) { $q228Y += [double]::Parse($q228T[$q228I], $q228Inv) }
            if ([Math]::Abs($q228Y / 24 - 76.2) -lt 0.01) { $q228Discs++ }
        }
    }
}
$q228Ok = ($q228Hits -eq "1 1 1") -and ($q228Strokes -eq 42) -and ($q228Bad -eq 0) -and ($q228Discs -eq 42) -and ($uq228.ok -eq $true) -and ($uq228.steps_done -eq $uq228.steps_total)
Write-Host "Q-228 linestyle $q228Ok $($uq228.steps_done) / $($uq228.steps_total) patch hits $q228Hits strokes $q228Strokes bad $q228Bad discs $q228Discs"
$sheetsOk = $sheetsOk -and $q228Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228Ok'
# QUEUE Q-228 phase 2: portlook - the sample with the port SIG of Child.SchDoc made an input (a wire ends on its
# Location end) and one record of Top.SchDoc turned into an unconnected output port, Alignment 2 (both patches hit
# once): each sheet draws its port in the measured look with one arrow tip, no placeholder, Top's port can be selected
# (ui-script); the Smart PDF pages have both bodies as filled 5-corner paths - SIG with its tip on the wired
# Location end (127.0, 50.8) mm, the output with its tip on the far end (190.5, 76.2) mm
$uq228p = Read-Json (Join-Path $Out "ui_script_portlook.json")
$q228pHitsF = Join-Path $Out "patch_portlook.txt"
$q228pHits = ""
if (Test-Path $q228pHitsF) { $q228pHits = (Get-Content $q228pHitsF -Raw).Trim() }
$q228pPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_portlook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228pWant = @(
    @(128.27, 52.07, 142.24, 52.07, 142.24, 49.53, 128.27, 49.53, 127.0, 50.8),
    @(152.4, 77.47, 189.23, 77.47, 190.5, 76.2, 189.23, 74.93, 152.4, 74.93)
)
$q228pFound = @($false, $false); $q228pPaths = 0
if (Test-Path $q228pPdf) {
    $q228pInv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228pLn in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228pPdf)) -split "\n")) {
        $q228pT = $q228pLn.Split(" ")
        if ($q228pLn.EndsWith(" h f") -and ($q228pT.Count -eq 17)) {
            $q228pPaths++
            for ($q228pW = 0; $q228pW -lt 2; $q228pW++) {
                $q228pSame = $true
                for ($q228pI = 0; $q228pI -lt 5; $q228pI++) {
                    $q228pX = 0.0; $q228pY = 0.0
                    if (-not ([double]::TryParse($q228pT[3 * $q228pI], [System.Globalization.NumberStyles]::Float, $q228pInv, [ref]$q228pX) -and [double]::TryParse($q228pT[3 * $q228pI + 1], [System.Globalization.NumberStyles]::Float, $q228pInv, [ref]$q228pY))) { $q228pSame = $false; break }
                    if (([Math]::Abs($q228pX - $q228pWant[$q228pW][2 * $q228pI]) -ge 0.01) -or ([Math]::Abs($q228pY - $q228pWant[$q228pW][2 * $q228pI + 1]) -ge 0.01)) { $q228pSame = $false; break }
                }
                if ($q228pSame) { $q228pFound[$q228pW] = $true }
            }
        }
    }
}
$q228pOk = ($q228pHits -eq "1 1") -and $q228pFound[0] -and $q228pFound[1] -and ($uq228p.ok -eq $true) -and ($uq228p.steps_done -eq $uq228p.steps_total)
Write-Host "Q-228 portlook $q228pOk $($uq228p.steps_done) / $($uq228p.steps_total) patch hits $q228pHits paths $q228pPaths wired=$($q228pFound[0]) free=$($q228pFound[1])"
$sheetsOk = $sheetsOk -and $q228pOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228pOk'
# QUEUE Q-228 phase 3: entrylook - the sample with the right-side input entry LIN_TX given the arrow kind Arrow (the
# patch hits once): Top.SchDoc draws both entries in the measured look, two pointed ends, one Arrow, no placeholder
# (ui-script); the Smart PDF page has IN_POS as a filled 5-corner path with its tip on the symbol edge (25.4, 106.68) mm
# and the head piece of LIN_TX with its tip 120 mil inside the right edge (73.152, 121.92) mm (corner sets, any order)
$uq228e = Read-Json (Join-Path $Out "ui_script_entrylook.json")
$q228eHitsF = Join-Path $Out "patch_entrylook.txt"
$q228eHits = ""
if (Test-Path $q228eHitsF) { $q228eHits = (Get-Content $q228eHitsF -Raw).Trim() }
$q228ePdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_entrylook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228eWant = @(
    @(25.4, 106.68, 26.416, 107.696, 29.21, 107.696, 29.21, 105.664, 26.416, 105.664),
    @(74.1172, 122.174, 73.152, 121.92, 74.1172, 121.666)
)
$q228eFound = @($false, $false); $q228ePaths = 0
if (Test-Path $q228ePdf) {
    $q228eInv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228eLn in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228ePdf)) -split "\n")) {
        if (-not $q228eLn.EndsWith(" h f")) { continue }
        $q228eT = $q228eLn.Split(" ")
        $q228eN = @()
        foreach ($q228eTok in $q228eT) {
            $q228eV = 0.0
            if ([double]::TryParse($q228eTok, [System.Globalization.NumberStyles]::Float, $q228eInv, [ref]$q228eV)) { $q228eN += $q228eV }
        }
        $q228ePaths++
        for ($q228eW = 0; $q228eW -lt 2; $q228eW++) {
            $q228eWv = $q228eWant[$q228eW]
            if ($q228eN.Count -ne $q228eWv.Count) { continue }
            $q228eAll = $true
            for ($q228eI = 0; $q228eI -lt $q228eWv.Count; $q228eI += 2) {
                $q228eAny = $false
                for ($q228eK = 0; $q228eK -lt $q228eN.Count; $q228eK += 2) {
                    if (([Math]::Abs($q228eN[$q228eK] - $q228eWv[$q228eI]) -lt 0.01) -and ([Math]::Abs($q228eN[$q228eK + 1] - $q228eWv[$q228eI + 1]) -lt 0.01)) { $q228eAny = $true; break }
                }
                if (-not $q228eAny) { $q228eAll = $false; break }
            }
            if ($q228eAll) { $q228eFound[$q228eW] = $true }
        }
    }
}
$q228eOk = ($q228eHits -eq "1") -and $q228eFound[0] -and $q228eFound[1] -and ($uq228e.ok -eq $true) -and ($uq228e.steps_done -eq $uq228e.steps_total)
Write-Host "Q-228 entrylook $q228eOk $($uq228e.steps_done) / $($uq228e.steps_total) patch hits $q228eHits paths $q228ePaths in_pos=$($q228eFound[0]) arrow=$($q228eFound[1])"
$sheetsOk = $sheetsOk -and $q228eOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228eOk'
# QUEUE Q-228: noerclook - the sample with the No ERC marker of Child.SchDoc (Orientation 1) turned into a Triangle
# (the patch hits once): Child.SchDoc draws one No ERC marker as the Triangle, no placeholder, it can be selected
# (ui-script); the Smart PDF page has it as a filled 3-corner path with its apex on the hot spot (177.8, 63.5) mm and the
# top edge 46.19 mil above, 53.33 mil wide - the reference export (corner set, any order)
$uq228n = Read-Json (Join-Path $Out "ui_script_noerclook.json")
$q228nHitsF = Join-Path $Out "patch_noerclook.txt"
$q228nHits = ""
if (Test-Path $q228nHitsF) { $q228nHits = (Get-Content $q228nHitsF -Raw).Trim() }
$q228nPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_noerclook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228nWant = @(177.8, 63.5, 178.4774, 64.6733, 177.1226, 64.6733)
$q228nFound = $false; $q228nPaths = 0
if (Test-Path $q228nPdf) {
    $q228nInv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228nLn in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228nPdf)) -split "\n")) {
        if (-not $q228nLn.EndsWith(" h f")) { continue }
        $q228nN = @()
        foreach ($q228nTok in $q228nLn.Split(" ")) {
            $q228nV = 0.0
            if ([double]::TryParse($q228nTok, [System.Globalization.NumberStyles]::Float, $q228nInv, [ref]$q228nV)) { $q228nN += $q228nV }
        }
        $q228nPaths++
        if ($q228nN.Count -ne $q228nWant.Count) { continue }
        $q228nAll = $true
        for ($q228nI = 0; $q228nI -lt $q228nWant.Count; $q228nI += 2) {
            $q228nAny = $false
            for ($q228nK = 0; $q228nK -lt $q228nN.Count; $q228nK += 2) {
                if (([Math]::Abs($q228nN[$q228nK] - $q228nWant[$q228nI]) -lt 0.01) -and ([Math]::Abs($q228nN[$q228nK + 1] - $q228nWant[$q228nI + 1]) -lt 0.01)) { $q228nAny = $true; break }
            }
            if (-not $q228nAny) { $q228nAll = $false; break }
        }
        if ($q228nAll) { $q228nFound = $true }
    }
}
$q228nOk = ($q228nHits -eq "1") -and $q228nFound -and ($uq228n.ok -eq $true) -and ($uq228n.steps_done -eq $uq228n.steps_total)
Write-Host "Q-228 noerclook $q228nOk $($uq228n.steps_done) / $($uq228n.steps_total) patch hits $q228nHits paths $q228nPaths triangle=$q228nFound"
$sheetsOk = $sheetsOk -and $q228nOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228nOk'
# QUEUE Q-230: harnesslook - the sample's Harness/Harness.SchDoc keeps its harness objects in the second record list
# (stream Additional): drawn 2 connectors / 2 entries / 1 type / 2 signal harnesses / 1 harness port, no placeholder; the
# port moved, saved, reopened with the same harness objects (ui-script); the saved file still holds the four record
# kinds; the Smart PDF page has the measured colours #CBDAFF outer stroke, #EDF2FB connector fill, #D5E4FF port fill
$uq230 = Read-Json (Join-Path $Out "ui_script_harnesslook.json")
$q230Dir = Join-Path (Join-Path $Out "sample_harnesslook") "Harness"
$q230Sch = Join-Path $q230Dir "Harness.SchDoc"
$q230Saved = $false
if (Test-Path $q230Sch) {
    $q230Txt = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q230Sch))
    $q230Saved = $q230Txt.Contains("|RECORD=215|") -and $q230Txt.Contains("|RECORD=216|") -and $q230Txt.Contains("|RECORD=217|") -and $q230Txt.Contains("|RECORD=218|")
}
$q230Pdf = Join-Path (Join-Path (Join-Path $q230Dir "Project Outputs for Harness") "PDF") "Harness.pdf"
$q230Cols = @($false, $false, $false)
if (Test-Path $q230Pdf) {
    $q230L = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q230Pdf)) -split "\n"
    $q230Want = @("0.796 0.855 1 RG", "0.929 0.949 0.984 rg", "0.835 0.894 1 rg")
    for ($q230I = 0; $q230I -lt 3; $q230I++) { $q230Cols[$q230I] = ($q230L -ccontains $q230Want[$q230I]) }
}
$q230Ok = $q230Saved -and ($q230Cols -notcontains $false) -and ($uq230.ok -eq $true) -and ($uq230.steps_done -eq $uq230.steps_total)
Write-Host "Q-230 harnesslook $q230Ok saved=$q230Saved pdf=$($q230Cols -join ',') $($uq230.steps_done) / $($uq230.steps_total)"
$sheetsOk = $sheetsOk -and $q230Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q230Ok'
# QUEUE Q-228: pinsymlook - the sample with pin 1 of R1 on Child.SchDoc (pointing up from the body edge) turned into an
# I/O pin (the patch hits once): Child.SchDoc draws its two direction triangles, no placeholder (ui-script); the Smart
# PDF page has both as filled 3-corner paths - inner tip on the body edge (76.2, 81.28) mm, base 60 mil out; outer base
# 70 mil, tip 130 mil out - the reference export of the pin scratch sheet (corner sets, any order)
$uq228y = Read-Json (Join-Path $Out "ui_script_pinsymlook.json")
$q228yHitsF = Join-Path $Out "patch_pinsymlook.txt"
$q228yHits = ""
if (Test-Path $q228yHitsF) { $q228yHits = (Get-Content $q228yHitsF -Raw).Trim() }
$q228yPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_pinsymlook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228yWant = @(@(76.2, 81.28, 75.692, 82.804, 76.708, 82.804), @(76.2, 84.582, 75.692, 83.058, 76.708, 83.058))
$q228yFound = @($false, $false); $q228yPaths = 0
if (Test-Path $q228yPdf) {
    $q228yInv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228yLn in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228yPdf)) -split "\n")) {
        if (-not $q228yLn.EndsWith(" h f")) { continue }
        $q228yN = @()
        foreach ($q228yTok in $q228yLn.Split(" ")) {
            $q228yV = 0.0
            if ([double]::TryParse($q228yTok, [System.Globalization.NumberStyles]::Float, $q228yInv, [ref]$q228yV)) { $q228yN += $q228yV }
        }
        $q228yPaths++
        if ($q228yN.Count -ne 6) { continue }
        for ($q228yW = 0; $q228yW -lt 2; $q228yW++) {
            $q228ySet = $q228yWant[$q228yW]
            $q228yAll = $true
            for ($q228yI = 0; $q228yI -lt 6; $q228yI += 2) {
                $q228yAny = $false
                for ($q228yK = 0; $q228yK -lt 6; $q228yK += 2) {
                    if (([Math]::Abs($q228yN[$q228yK] - $q228ySet[$q228yI]) -lt 0.01) -and ([Math]::Abs($q228yN[$q228yK + 1] - $q228ySet[$q228yI + 1]) -lt 0.01)) { $q228yAny = $true; break }
                }
                if (-not $q228yAny) { $q228yAll = $false; break }
            }
            if ($q228yAll) { $q228yFound[$q228yW] = $true }
        }
    }
}
$q228yOk = ($q228yHits -eq "1") -and $q228yFound[0] -and $q228yFound[1] -and ($uq228y.ok -eq $true) -and ($uq228y.steps_done -eq $uq228y.steps_total)
Write-Host "Q-228 pinsymlook $q228yOk $($uq228y.steps_done) / $($uq228y.steps_total) patch hits $q228yHits paths $q228yPaths inner=$($q228yFound[0]) outer=$($q228yFound[1])"
$sheetsOk = $sheetsOk -and $q228yOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228yOk'
# QUEUE Q-228: imagelook - Top.SchDoc of the sample draws its embedded logo (64 x 64 PNG, transparent corners), no
# placeholder (ui-script); the Smart PDF holds it as one image XObject at source resolution with an /SMask whose
# samples keep the transparency, drawn in the Location / Corner box 9800..10400 x 600..1200 mil (reference export:
# image + soft mask, exactly in the box)
$uq228i = Read-Json (Join-Path $Out "ui_script_imagelook.json")
$q228iPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_imagelook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228iDo = $false; $q228iRgb = $false; $q228iAlpha = $false; $q228iLen = 0
if (Test-Path $q228iPdf) {
    $q228iBytes = [System.IO.File]::ReadAllBytes($q228iPdf)
    $q228iTxt = [System.Text.Encoding]::GetEncoding(28591).GetString($q228iBytes)
    $q228iInv = [System.Globalization.CultureInfo]::InvariantCulture
    $q228iWant = @(15.24, 0.0, 0.0, 15.24, 248.92, 15.24)
    foreach ($q228iLn in ($q228iTxt -split "\n")) {
        if (-not $q228iLn.EndsWith("cm /I1 Do Q")) { continue }
        $q228iN = @()
        foreach ($q228iTok in $q228iLn.Split(" ")) {
            $q228iV = 0.0
            if ([double]::TryParse($q228iTok, [System.Globalization.NumberStyles]::Float, $q228iInv, [ref]$q228iV)) { $q228iN += $q228iV }
        }
        if ($q228iN.Count -ne 6) { continue }
        $q228iAll = $true
        for ($q228iI = 0; $q228iI -lt 6; $q228iI++) { if ([Math]::Abs($q228iN[$q228iI] - $q228iWant[$q228iI]) -ge 0.02) { $q228iAll = $false } }
        if ($q228iAll) { $q228iDo = $true }
    }
    $q228iRgb = $q228iTxt.Contains("/Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask ")
    $q228iM = [regex]::Match($q228iTxt, "/Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length (\d+) /Filter /FlateDecode >>\nstream\n")
    if ($q228iM.Success) {
        try {
            # zlib stream: skip the 2-byte header, raw deflate after it (the 4-byte checksum at the end is not read)
            $q228iStart = $q228iM.Index + $q228iM.Length
            $q228iZ = New-Object System.IO.MemoryStream($q228iBytes, ($q228iStart + 2), ([int]$q228iM.Groups[1].Value - 2))
            $q228iD = New-Object System.IO.Compression.DeflateStream($q228iZ, [System.IO.Compression.CompressionMode]::Decompress)
            $q228iOut = New-Object System.IO.MemoryStream
            $q228iD.CopyTo($q228iOut); $q228iD.Close()
            $q228iA = $q228iOut.ToArray(); $q228iLen = $q228iA.Length
            $q228iMin = 255; $q228iMax = 0
            foreach ($q228iB in $q228iA) { if ($q228iB -lt $q228iMin) { $q228iMin = $q228iB }; if ($q228iB -gt $q228iMax) { $q228iMax = $q228iB } }
            $q228iAlpha = ($q228iLen -eq 4096) -and ($q228iMin -lt 255) -and ($q228iMax -eq 255)
        } catch { $q228iAlpha = $false }
    }
}
$q228iOk = $q228iDo -and $q228iRgb -and $q228iAlpha -and ($uq228i.ok -eq $true) -and ($uq228i.steps_done -eq $uq228i.steps_total)
Write-Host "Q-228 imagelook $q228iOk do=$q228iDo rgb=$q228iRgb alpha=$q228iAlpha $q228iLen $($uq228i.steps_done) / $($uq228i.steps_total)"
$sheetsOk = $sheetsOk -and $q228iOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228iOk'
# QUEUE Q-228: directivelook - Child.SchDoc of the sample draws its directive (Parameter Set, Style Large, Orientation 0)
# as measured, no placeholder, a click inside the circle selects it (ui-script); the Smart PDF page has the circle of
# 120 mil as a closed outline around (168.148, 50.8) mm (radius 1.524 mm) and the 60-mil stem (165.1 .. 166.624, 50.8)
# mm - the reference export of the directive scratch sheet
$uq228d = Read-Json (Join-Path $Out "ui_script_directivelook.json")
$q228dPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_directivelook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228dCircle = $false; $q228dStem = $false; $q228dPaths = 0
if (Test-Path $q228dPdf) {
    $q228dInv = [System.Globalization.CultureInfo]::InvariantCulture
    foreach ($q228dLn in ([System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228dPdf)) -split "\n")) {
        $q228dClosed = $q228dLn.EndsWith(" h S")
        if ((-not $q228dClosed) -and (-not $q228dLn.EndsWith(" l S"))) { continue }
        $q228dN = @()
        foreach ($q228dTok in $q228dLn.Split(" ")) {
            $q228dV = 0.0
            if ([double]::TryParse($q228dTok, [System.Globalization.NumberStyles]::Float, $q228dInv, [ref]$q228dV)) { $q228dN += $q228dV }
        }
        if ($q228dClosed) {
            if ($q228dN.Count -lt 32) { continue }
            $q228dPaths++
            $q228dAll = $true
            for ($q228dK = 0; $q228dK + 1 -lt $q228dN.Count; $q228dK += 2) {
                $q228dR = [Math]::Sqrt([Math]::Pow($q228dN[$q228dK] - 168.148, 2) + [Math]::Pow($q228dN[$q228dK + 1] - 50.8, 2))
                if ([Math]::Abs($q228dR - 1.524) -ge 0.02) { $q228dAll = $false; break }
            }
            if ($q228dAll) { $q228dCircle = $true }
        } elseif ($q228dN.Count -eq 4) {
            if (([Math]::Abs($q228dN[0] - 165.1) -lt 0.01) -and ([Math]::Abs($q228dN[1] - 50.8) -lt 0.01) -and ([Math]::Abs($q228dN[2] - 166.624) -lt 0.01) -and ([Math]::Abs($q228dN[3] - 50.8) -lt 0.01)) { $q228dStem = $true }
        }
    }
}
$q228dOk = $q228dCircle -and $q228dStem -and ($uq228d.ok -eq $true) -and ($uq228d.steps_done -eq $uq228d.steps_total)
Write-Host "Q-228 directivelook $q228dOk circle=$q228dCircle stem=$q228dStem paths $q228dPaths $($uq228d.steps_done) / $($uq228d.steps_total)"
$sheetsOk = $sheetsOk -and $q228dOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228dOk'
# QUEUE Q-228: pintextlook - the sample with pin 1 of R1 on Child.SchDoc (Passive, pointing up from the body edge at
# (3000, 3200) mil) showing its name and designator (the patch hits once): no direction symbol, no placeholder
# (ui-script); the Smart PDF page has both texts turned 90 degrees at the measured baselines - designator '1' starts at
# (75.717, 83.312) mm (19 mil left of the line, 80 mil out), name '1' on x 76.987 mm (31 mil right of the line) ending
# 69.5 mil inside the edge (start between 77.5 and 79.515 mm) - the reference export of the pin scratch sheet
$uq228t = Read-Json (Join-Path $Out "ui_script_pintextlook.json")
$q228tHitsF = Join-Path $Out "patch_pintextlook.txt"
$q228tHits = ""
if (Test-Path $q228tHitsF) { $q228tHits = (Get-Content $q228tHitsF -Raw).Trim() }
$q228tPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_pintextlook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228tDes = $false; $q228tName = $false; $q228tTexts = 0
if (Test-Path $q228tPdf) {
    $q228tInv = [System.Globalization.CultureInfo]::InvariantCulture
    $q228tAll = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228tPdf))
    foreach ($q228tLn in ($q228tAll -split "\n")) {
        if ((Get-PdfRowText $q228tAll $q228tLn) -cne "1") { continue }
        $q228tHead = ($q228tLn -split " Tm ")[0]
        $q228tHead = ($q228tHead -split " Tf ")[-1]
        $q228tN = @()
        foreach ($q228tTok in $q228tHead.Split(" ")) {
            $q228tV = 0.0
            if ([double]::TryParse($q228tTok, [System.Globalization.NumberStyles]::Float, $q228tInv, [ref]$q228tV)) { $q228tN += $q228tV }
        }
        if ($q228tN.Count -ne 6) { continue }
        if (-not (([Math]::Abs($q228tN[0]) -lt 0.001) -and ($q228tN[1] -gt 0))) { continue }
        $q228tTexts++
        if (([Math]::Abs($q228tN[4] - 75.717) -lt 0.02) -and ([Math]::Abs($q228tN[5] - 83.312) -lt 0.02)) { $q228tDes = $true }
        if (([Math]::Abs($q228tN[4] - 76.987) -lt 0.02) -and ($q228tN[5] -gt 77.5) -and ($q228tN[5] -lt 79.515)) { $q228tName = $true }
    }
}
$q228tOk = ($q228tHits -eq "1") -and $q228tDes -and $q228tName -and ($uq228t.ok -eq $true) -and ($uq228t.steps_done -eq $uq228t.steps_total)
Write-Host "Q-228 pintextlook $q228tOk designator=$q228tDes name=$q228tName texts $q228tTexts $($uq228t.steps_done) / $($uq228t.steps_total) patch hits $q228tHits"
$sheetsOk = $sheetsOk -and $q228tOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228tOk'
# QUEUE Q-228: partorderlook - the sample with the Designator R1 and the Comment 10k of R1 on Child.SchDoc moved in front
# of its body rectangle and pins in the file (the patch hits once): no placeholder (ui-script); on the Smart PDF page of
# Child.SchDoc both texts are drawn after the solid body fill (1 1 0.69 rg) - the reference draws a part's Designator and
# Comment after all children of the part (RefEDA Kind 9)
$uq228o = Read-Json (Join-Path $Out "ui_script_partorderlook.json")
$q228oHitsF = Join-Path $Out "patch_partorderlook.txt"
$q228oHits = ""
if (Test-Path $q228oHitsF) { $q228oHits = (Get-Content $q228oHitsF -Raw).Trim() }
$q228oPdf = Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_partorderlook") "Project Outputs for Demo") "PDF") "Demo.pdf"
$q228oOrder = $false; $q228oFills = @(); $q228oTexts = @()
if (Test-Path $q228oPdf) {
    $q228oAll = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q228oPdf))
    $q228oPages = @(($q228oAll -split "endstream") | Where-Object { $q228oPg = $_; @($q228oPg -split "\n" | Where-Object { (Get-PdfRowText $q228oAll $_) -ceq "R1" }).Count -gt 0 })
    if ($q228oPages.Count -eq 1) {
        $q228oLines = $q228oPages[0] -split "\n"
        for ($q228oI = 0; $q228oI -lt $q228oLines.Count; $q228oI++) {
            if ($q228oLines[$q228oI] -ceq "1 1 0.69 rg") { $q228oFills += $q228oI }
            $q228oRt = Get-PdfRowText $q228oAll $q228oLines[$q228oI]
            if (($q228oRt -ceq "R1") -or ($q228oRt -ceq "10k")) { $q228oTexts += $q228oI }
        }
        $q228oOrder = ($q228oFills.Count -ge 1) -and ($q228oTexts.Count -eq 2) -and (($q228oFills | Measure-Object -Maximum).Maximum -lt ($q228oTexts | Measure-Object -Minimum).Minimum)
    }
}
$q228oOk = ($q228oHits -eq "1") -and $q228oOrder -and ($uq228o.ok -eq $true) -and ($uq228o.steps_done -eq $uq228o.steps_total)
Write-Host "Q-228 partorderlook $q228oOk order=$q228oOrder fills $($q228oFills -join ',') texts $($q228oTexts -join ',') $($uq228o.steps_done) / $($uq228o.steps_total) patch hits $q228oHits"
$sheetsOk = $sheetsOk -and $q228oOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q228oOk'
# QUEUE Q-229 Ph2: tfzoom - the sample Top sheet's Clip to Area note keeps its lines at every zoom (4 drawn, 2 cut or
# hidden below the frame; layout in sheet units, RefEDA Kind 7): the opening zoom and 6 zooms, all checked by the ui-script
$uq229z = Read-Json (Join-Path $Out "ui_script_tfzoom.json")
$q229zOk = ($uq229z.ok -eq $true) -and ($uq229z.steps_done -eq $uq229z.steps_total)
$q229zLast = @($uq229z.steps | Where-Object { $_.path -like "note lines after zoom 6*" } | ForEach-Object { $_.detail }) -join ""
Write-Host "Q-229 tfzoom $q229zOk $($uq229z.steps_done) / $($uq229z.steps_total) $q229zLast"
$sheetsOk = $sheetsOk -and $q229zOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q229zOk'
# QUEUE Q-229 Ph3: tfsharp - window screenshots of the sample note zoomed to about 0.8, 2.4 and 4 px/mil: the stem edge
# of the r goes from < 20 % to > 80 % ink within 1.5 device px (spec F), all checked by the ui-script
$uq229s = Read-Json (Join-Path $Out "ui_script_tfsharp.json")
$q229sOk = ($uq229s.ok -eq $true) -and ($uq229s.steps_done -eq $uq229s.steps_total)
$q229sEdges = @($uq229s.steps | Where-Object { $_.path -like "screenshot: stem edge*" } | ForEach-Object { $_.detail }) -join "; "
Write-Host "Q-229 tfsharp $q229sOk $($uq229s.steps_done) / $($uq229s.steps_total) $q229sEdges"
$sheetsOk = $sheetsOk -and $q229sOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q229sOk'
# QUEUE Q-229 Ph4: tfpdf - File > Smart PDF... of the sample: the Top sheet's Clip to Area note lines are written from the
# layout (spec D): "row 2" / "row 4" baselines 2219.9 / 2020.3 mil (+- 1.5) on the page, "row 5" / "row 6" (below the
# frame) not written
$uq229p = Read-Json (Join-Path $Out "ui_script_tfpdf.json")
$q229pPath = Join-Path $Out "sample_tfpdf\Project Outputs for Demo\PDF\Demo.pdf"
$q229pText = if (Test-Path $q229pPath) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($q229pPath)) } else { "" }
function Get-Q229pBase([string]$t) {
    foreach ($l in ($q229pText -split "`n")) {
        if ((Get-PdfRowText $q229pText $l) -ceq $t) {
            $head = @(($l -split " Tm ")[0] -split " " | Where-Object { $_ -ne "" })
            return [double]::Parse($head[-1], [System.Globalization.CultureInfo]::InvariantCulture) / 0.0254
        }
    }
    return $null
}
$q229pB = @(); foreach ($q229pT in @("row 2", "row 4", "row 5", "row 6")) { $q229pB += , (Get-Q229pBase $q229pT) }
$q229pOk = ($uq229p.ok -eq $true) -and ($uq229p.steps_done -eq $uq229p.steps_total) -and ($null -ne $q229pB[0]) -and ([math]::Abs($q229pB[0] - 2219.9) -le 1.5) -and ($null -ne $q229pB[1]) -and ([math]::Abs($q229pB[1] - 2020.3) -le 1.5) -and ($null -eq $q229pB[2]) -and ($null -eq $q229pB[3])
Write-Host "Q-229 tfpdf $q229pOk $($uq229p.steps_done) / $($uq229p.steps_total) baselines row 2/4/5/6 mil $($q229pB -join ' / ')"
$sheetsOk = $sheetsOk -and $q229pOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q229pOk'
# QUEUE Q-227 phase 5b: boardlayers - the sample board with its SIG track moved to the Top Paste layer (layer byte
# patched once): the layer is off by default, View Configuration offers it, switched on it has a layer tab, is drawn and
# the track can be selected, Hide Layer takes it away again (all checked by the ui-script); here: the patch hit once
$uq227b = Read-Json (Join-Path $Out "ui_script_boardlayers.json")
$q227bHitsF = Join-Path $Out "patch_boardlayers.txt"
$q227bHits = ""
if (Test-Path $q227bHitsF) { $q227bHits = (Get-Content $q227bHitsF -Raw).Trim() }
$q227bOk = ($q227bHits -eq "1") -and ($uq227b.ok -eq $true) -and ($uq227b.steps_done -eq $uq227b.steps_total)
Write-Host "Q-227 boardlayers $q227bOk $($uq227b.steps_done) / $($uq227b.steps_total) patch hits $q227bHits"
$sheetsOk = $sheetsOk -and $q227bOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q227bOk'
# QUEUE Q-227 phase 5c: boardundrawn - the sample board with its stored pour fill region damaged (patch hit once): one
# Messages line (placeholder + reader note), one placeholder drawn, the row jumps to it and selects the pour, Repour All
# takes it away (ui-script); the headless --render-inventory: the sample project lists its board (0 silent), the
# patched board 1 placeholder on a polygon pour row + 1 reader note (exit 0), with the test hook silent tracks (exit 3);
# the reports hold numbers and our own kind / layer names only
$uq227c = Read-Json (Join-Path $Out "ui_script_boardundrawn.json")
$q227cHitsF = Join-Path $Out "patch_boardundrawn.txt"
$q227cHits = ""
if (Test-Path $q227cHitsF) { $q227cHits = (Get-Content $q227cHitsF -Raw).Trim() }
$rib = Read-Json $ribF; $ribs = Read-Json $ribsF
$riBoards = @($ri.boards)
$q227cSample = ($riBoards.Count -eq 1) -and ($riBoards[0].silent -eq 0) -and ($riBoards[0].objects -gt 0) -and ($ri.skipped -eq 0)
$ribPh = (@($rib.boards | ForEach-Object { $_.rows } | Where-Object { $_.placeholder -gt 0 } | ForEach-Object { "$($_.kind)x$($_.placeholder)" }) -join " ")
$q227cPatched = ($rib.ok -eq $true) -and ($rib.documents -eq 1) -and ($rib.silent -eq 0) -and ($rib.placeholder -eq 1) -and ($rib.skipped -eq 1) -and ($ribPh -eq "polygon pourx1")
$ribsTracks = 0
@($ribs.boards | ForEach-Object { $_.rows } | Where-Object { $_.kind -eq "track" }) | ForEach-Object { $ribsTracks += $_.silent }
$q227cSilent = ($ribs.ok -eq $false) -and ($ribs.silent -gt 0) -and ($ribs.silent -eq $ribsTracks)
$ribText = (Get-Content -Raw -LiteralPath $ribF) + (Get-Content -Raw -LiteralPath $ribsF)
$q227cNoNames = -not ($ribText.Contains("PcbDoc") -or $ribText.Contains("PrjPcb") -or $ribText.Contains("sample") -or $ribText.Contains("malformed"))
$q227cOk = ($q227cHits -eq "1") -and (($ribCodes -join " ") -eq "0 3") -and $q227cSample -and $q227cPatched -and $q227cSilent -and $q227cNoNames -and ($uq227c.ok -eq $true) -and ($uq227c.steps_done -eq $uq227c.steps_total)
Write-Host "Q-227 boardundrawn $q227cOk $($uq227c.steps_done) / $($uq227c.steps_total) patch hits $q227cHits exit codes $($ribCodes -join ' ') sample=$q227cSample patched=$q227cPatched silent=$q227cSilent nonames=$q227cNoNames"
$sheetsOk = $sheetsOk -and $q227cOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q227cOk'
# tester issue #2 (N-044, D-093 point 5): dpimove - the main window gets the messages of a drag across monitors of
# different scale: the suggestion is kept during the drag, the window is inside the work area at its end
$udpm = Read-Json (Join-Path $Out "ui_script_dpimove.json")
$dpmDetail = [string](@($udpm.steps | Where-Object { "$($_.path)".StartsWith("drag with a scale change") } | ForEach-Object { $_.detail }) -join "")
$dpimoveOk = ($udpm.ok -eq $true) -and ($udpm.steps_done -eq $udpm.steps_total) -and $dpmDetail.Contains("Win32 window: drag keeps") -and $dpmDetail.Contains("model desktop: drag keeps")
Write-Host "issue-2 dpimove $dpimoveOk $($udpm.steps_done) / $($udpm.steps_total) $dpmDetail"
$sheetsOk = $sheetsOk -and $dpimoveOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $dpimoveOk'
# QUEUE Q-147 (P-env-0136 + P-shortcuts-0034): q147 - the zoom commands (View menu, Z menu, Ctrl+PgUp, Home,
# Shift+PgUp / PgDn, Fit All Objects) are checked by the ui-script itself against the host's view; nothing is saved
$uq147 = Read-Json (Join-Path $Out "ui_script_q147.json")
$q147Ok = ($uq147.ok -eq $true) -and ($uq147.steps_done -eq $uq147.steps_total)
Write-Host "Q-147 q147 $q147Ok $($uq147.steps_done) / $($uq147.steps_total)"
$sheetsOk = $sheetsOk -and $q147Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q147Ok'
# QUEUE Q-442: prjend - Repair Project File appended one empty section to Old.PrjPcb (it ended with its sheet)
$uq442 = Read-Json (Join-Path $Out "ui_script_prjend.json")
$q442Prj = Join-Path (Join-Path $Out "sample_prjend") "Old.PrjPcb"
$q442Saved = (Test-Path $q442Prj) -and ([System.IO.File]::ReadAllText($q442Prj).Replace("`r`n", "`n").EndsWith("[Document2]`nDocumentPath=Top.SchDoc`n[Configuration1]`nName=`n"))
$q442Ok = ($uq442.ok -eq $true) -and ($uq442.steps_done -eq $uq442.steps_total) -and $q442Saved
Write-Host "Q-442 prjend $q442Ok $($uq442.steps_done) / $($uq442.steps_total) saved $q442Saved"
$sheetsOk = $sheetsOk -and $q442Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q442Ok'
# QUEUE Q-390: netscope - the chosen Net Identifier Scope, Power Port Names and Higher Level Names Take Priority and Append Sheet Numbers are one line each in
# [Design], Allow Ports to Name Nets is off and Allow Single Pin Nets on there; every other line of the project file is as in the fresh sample
$uq390 = Read-Json (Join-Path $Out "ui_script_netscope.json")
$q390Text = { param($dir) $f = Join-Path (Join-Path $Out $dir) "Demo.PrjPcb"; if (Test-Path $f) { [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($f)) } else { "" } }
$q390Now = & $q390Text "sample_netscope"; $q390Was = & $q390Text "sample_fresh"
$q390Design = (($q390Now -split [regex]::Escape("[Design]`r`n"), 2)[-1] -split [regex]::Escape("`r`n["))[0]
$q390Saved = @(
  (@(@('HierarchyMode=1', 'AllowPortNetNames=0', 'PowerPortNamesTakePriority=1', 'NameNetsHierarchically=1', 'AppendSheetNumberToLocalNets=1', 'NetlistSinglePinNets=1') | Where-Object { @($q390Design -split "`r`n") -cnotcontains $_ }).Count -eq 0),
  (($q390Was.Length -gt 0) -and ($q390Now.Replace("HierarchyMode=1`r`n", "").Replace("PowerPortNamesTakePriority=1`r`n", "").Replace("NameNetsHierarchically=1`r`n", "").Replace("AppendSheetNumberToLocalNets=1`r`n", "").Replace("AllowPortNetNames=0", "AllowPortNetNames=1").Replace("NetlistSinglePinNets=1", "NetlistSinglePinNets=0") -ceq $q390Was))
)
$q390Ok = (@($q390Saved | Where-Object { $_ -ne $true }).Count -eq 0) -and ($q390Saved.Count -eq 2) -and ($uq390.ok -eq $true) -and ($uq390.steps_done -eq $uq390.steps_total)
Write-Host "Q-390 netscope $q390Ok $($uq390.steps_done) / $($uq390.steps_total) saved $($q390Saved -join ',')"
$sheetsOk = $sheetsOk -and $q390Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q390Ok'
# QUEUE Q-163 (D-080): wslink - a project linked to a Workspace warns on open and before the first save (Cancel saves
# nothing, Save Anyway saves); checked here: the sheet on disk differs from the fresh sample (it was saved) and the
# project file is unchanged (nothing rewrote the mark)
$uq163 = Read-Json (Join-Path $Out "ui_script_wslink.json")
$q163Dir = Join-Path $Out "sample_wslink"
$q163Top = Join-Path $q163Dir "Top.SchDoc"; $q163Fresh = Join-Path (Join-Path $Out "sample_fresh") "Top.SchDoc"
$q163Saved = (Test-Path $q163Top) -and (Test-Path $q163Fresh) -and ((Get-FileHash $q163Top).Hash -ne (Get-FileHash $q163Fresh).Hash)
$q163Prj = Join-Path $q163Dir "Linked.PrjPcb"
$q163Mark = (Test-Path $q163Prj) -and ((Get-Content $q163Prj -Raw) -match [regex]::Escape("ManagedProjectGUID={0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0}"))
$q163Ok = ($uq163.ok -eq $true) -and ($uq163.steps_done -eq $uq163.steps_total) -and $q163Saved -and $q163Mark
Write-Host "Q-163 wslink $q163Ok $($uq163.steps_done) / $($uq163.steps_total) saved $q163Saved mark kept $q163Mark"
$sheetsOk = $sheetsOk -and $q163Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q163Ok'
# QUEUE R-Q-123 (review S1-1): rq123 - a saved Connection Color set back to Default is saved: the DP_P record of Nets6
# carries no COLOR key
$urq123 = Read-Json (Join-Path $Out "ui_script_rq123.json")
$rq123Nets = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_rq123") "Demo.PcbDoc") "Nets6/Data"))
$rq123Dp = @($rq123Nets -split [char]0 | Where-Object { ($_ + "|").Contains("|NAME=DP_P|") })
$rq123Saved = @($rq123Dp.Count, @($rq123Dp | Where-Object { $_.Contains("|COLOR=") }).Count)
$rq123Ok = ($rq123Saved[0] -eq 1) -and ($rq123Saved[1] -eq 0) -and ($urq123.ok -eq $true) -and ($urq123.steps_done -eq $urq123.steps_total)
Write-Host "R-Q-123 rq123 $rq123Ok $($urq123.steps_done) / $($urq123.steps_total) $($rq123Saved -join ',')"
$sheetsOk = $sheetsOk -and $rq123Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq123Ok'
# QUEUE R-Q-124 (review S1-1): rq124 - on a sheet Filter > Apply Filter finds the designator Create Expression wrote
# the expression for (1), and the misspelt Not IsWier is named and matches nothing (every check is a step of the script)
$urq124 = Read-Json (Join-Path $Out "ui_script_rq124.json")
$rq124Ok = ($urq124.ok -eq $true) -and ($urq124.steps_done -eq $urq124.steps_total)
Write-Host "R-Q-124 rq124 $rq124Ok $($urq124.steps_done) / $($urq124.steps_total)"
$sheetsOk = $sheetsOk -and $rq124Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq124Ok'
# QUEUE R-Q-129 (review S1-1): rq129 - the route whose last arc ends at the free GND pad goes on from the pad centre:
# a saved track (Tracks6, x1 y1 x2 y2 at bytes 13-29 of a record) has an end point at (300,900) mil = (3000000, 9000000)
$urq129 = Read-Json (Join-Path $Out "ui_script_rq129.json")
$rq129T = Get-CfbStream (Join-Path (Join-Path $Out "sample_rq129") "Demo.PcbDoc") "Tracks6/Data"
if ($null -eq $rq129T) { $rq129T = [byte[]]@() }
$rq129N = 0; $rq129I = 0
while ($rq129I + 5 -le $rq129T.Length) {
    $rq129L = [System.BitConverter]::ToUInt32($rq129T, $rq129I + 1)
    $rq129R = $rq129I + 5
    if (($rq129L -ge 29) -and ($rq129R + 29 -le $rq129T.Length)) {
        $x1 = [System.BitConverter]::ToInt32($rq129T, $rq129R + 13); $y1 = [System.BitConverter]::ToInt32($rq129T, $rq129R + 17)
        $x2 = [System.BitConverter]::ToInt32($rq129T, $rq129R + 21); $y2 = [System.BitConverter]::ToInt32($rq129T, $rq129R + 25)
        if ((($x1 -eq 3000000) -and ($y1 -eq 9000000)) -or (($x2 -eq 3000000) -and ($y2 -eq 9000000))) { $rq129N++ }
    }
    $rq129I += 5 + $rq129L
}
$rq129Ok = ($rq129N -ge 1) -and ($urq129.ok -eq $true) -and ($urq129.steps_done -eq $urq129.steps_total)
Write-Host "R-Q-129 rq129 $rq129Ok $($urq129.steps_done) / $($urq129.steps_total) tracks at the pad $rq129N"
$sheetsOk = $sheetsOk -and $rq129Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq129Ok'
# QUEUE Q-142: q142gloss - the staggered pair DP glossed as a pair: in the saved Tracks6 (net u16 at 3, x1 y1 x2 y2 at 13-29,
# 1e-4 mil; DP_P = net 2, DP_N = net 3) every DP track runs along a 45 degree direction, each member's two free ends are where
# it was drawn (P1 / P2, N1 / the free end 34.5 / 6.6 mm) and the length mismatch is at most 16.57 mil (RefEDA Item 6g)
$uq142 = Read-Json (Join-Path $Out "ui_script_q142gloss.json")
$q142T = Get-CfbStream (Join-Path (Join-Path $Out "sample_q142gloss") "Demo.PcbDoc") "Tracks6/Data"
if ($null -eq $q142T) { $q142T = [byte[]]@() }
$q142Len = @{ 2 = 0.0; 3 = 0.0 }; $q142Ends = @{ 2 = @{}; 3 = @{} }; $q142Is45 = $true; $q142I = 0
while ($q142I + 5 -le $q142T.Length) {
    $q142L = [System.BitConverter]::ToUInt32($q142T, $q142I + 1)
    $q142R = $q142I + 5
    if (($q142L -ge 29) -and ($q142R + 29 -le $q142T.Length)) {
        $q142N = [int][System.BitConverter]::ToUInt16($q142T, $q142R + 3)
        if (($q142N -eq 2) -or ($q142N -eq 3)) {
            $x1 = [System.BitConverter]::ToInt32($q142T, $q142R + 13); $y1 = [System.BitConverter]::ToInt32($q142T, $q142R + 17)
            $x2 = [System.BitConverter]::ToInt32($q142T, $q142R + 21); $y2 = [System.BitConverter]::ToInt32($q142T, $q142R + 25)
            $dx = [double]($x2 - $x1); $dy = [double]($y2 - $y1)
            $q142Len[$q142N] += [Math]::Sqrt($dx * $dx + $dy * $dy)
            if (-not (($dx -eq 0) -or ($dy -eq 0) -or ([Math]::Abs([Math]::Abs($dx) - [Math]::Abs($dy)) -le 2))) { $q142Is45 = $false }
            foreach ($q142P in @("$x1,$y1", "$x2,$y2")) {
                if ($q142Ends[$q142N].ContainsKey($q142P)) { $q142Ends[$q142N][$q142P]++ } else { $q142Ends[$q142N][$q142P] = 1 }
            }
        }
    }
    $q142I += 5 + $q142L
}
function Test-Q142Ends($ends, $want) {
    $got = @($ends.Keys | Where-Object { $ends[$_] % 2 -eq 1 } | ForEach-Object { , ([int[]]($_ -split ',')) } | Sort-Object { $_[0] }, { $_[1] })
    if ($got.Count -ne $want.Count) { return $false }
    for ($i = 0; $i -lt $want.Count; $i++) {
        if (([Math]::Abs($got[$i][0] - $want[$i][0]) -gt 2) -or ([Math]::Abs($got[$i][1] - $want[$i][1]) -gt 2)) { return $false }
    }
    return $true
}
$q142Mis = [Math]::Abs($q142Len[2] - $q142Len[3]) / 1e4
$q142EndsOk = (Test-Q142Ends $q142Ends[2] @(@(2519685, 3228346), @(12992126, 3228346))) -and (Test-Q142Ends $q142Ends[3] @(@(2519685, 2598425), @(13582677, 2598425)))
$q142Ok = $q142Is45 -and $q142EndsOk -and ($q142Mis -le 16.57) -and ($uq142.ok -eq $true) -and ($uq142.steps_done -eq $uq142.steps_total)
Write-Host ("Q-142 q142gloss $q142Ok $($uq142.steps_done) / $($uq142.steps_total) 45deg $q142Is45 ends $q142EndsOk mismatch mil {0:N3}" -f $q142Mis)
$sheetsOk = $sheetsOk -and $q142Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q142Ok'
# QUEUE Q-178: q178 - Interactive Routing never lays a track on top of a track of its own net (loops kept): in the saved
# Tracks6 (layer byte 0, net u16 at 3, x1 y1 x2 y2 at 13-29, width at 29, 1e-4 mil) no two tracks of one net and layer
# lie on top of each other (both ends of one inside the other's copper band, overlap over 10 um = 3937 units) and one
# SIG track goes down from the old track at y 600 mil (one end in its band, the other below 650 mil)
$uq178 = Read-Json (Join-Path $Out "ui_script_q178.json")
$q178T = Get-CfbStream (Join-Path (Join-Path $Out "sample_q178") "Demo.PcbDoc") "Tracks6/Data"
if ($null -eq $q178T) { $q178T = [byte[]]@() }
$q178R = New-Object System.Collections.ArrayList
$q178I = 0
while ($q178I + 5 -le $q178T.Length) {
    $q178L = [System.BitConverter]::ToUInt32($q178T, $q178I + 1)
    $q178B = $q178I + 5
    if (($q178L -ge 33) -and ($q178B + 33 -le $q178T.Length)) {
        [void]$q178R.Add(@([int]$q178T[$q178B], [int][System.BitConverter]::ToUInt16($q178T, $q178B + 3),
            [double][System.BitConverter]::ToInt32($q178T, $q178B + 13), [double][System.BitConverter]::ToInt32($q178T, $q178B + 17),
            [double][System.BitConverter]::ToInt32($q178T, $q178B + 21), [double][System.BitConverter]::ToInt32($q178T, $q178B + 25),
            [double][System.BitConverter]::ToInt32($q178T, $q178B + 29)))
    }
    $q178I += 5 + $q178L
}
function Test-Q178OnTop($p, $q) {
    $ax = $p[2]; $ay = $p[3]; $dx = $p[4] - $ax; $dy = $p[5] - $ay; $w = $p[6]
    $ln = [Math]::Sqrt($dx * $dx + $dy * $dy)
    if ($ln -lt 3937) { return $false }
    $ux = $dx / $ln; $uy = $dy / $ln
    $o0 = [Math]::Abs(($q[2] - $ax) * $uy - ($q[3] - $ay) * $ux)
    $o1 = [Math]::Abs(($q[4] - $ax) * $uy - ($q[5] - $ay) * $ux)
    if (($o0 -gt $w / 2) -or ($o1 -gt $w / 2)) { return $false }
    $s0 = ($q[2] - $ax) * $ux + ($q[3] - $ay) * $uy
    $s1 = ($q[4] - $ax) * $ux + ($q[5] - $ay) * $uy
    return ([Math]::Min([Math]::Max($s0, $s1), $ln) - [Math]::Max([Math]::Min($s0, $s1), 0)) -gt 3937
}
$q178Stacked = 0
for ($q178x = 0; $q178x -lt $q178R.Count; $q178x++) {
    for ($q178y = $q178x + 1; $q178y -lt $q178R.Count; $q178y++) {
        $q178a = $q178R[$q178x]; $q178b = $q178R[$q178y]
        if (($q178a[0] -eq $q178b[0]) -and ($q178a[1] -eq $q178b[1]) -and ($q178a[1] -ne 65535)) {
            if ((Test-Q178OnTop $q178a $q178b) -or (Test-Q178OnTop $q178b $q178a)) { $q178Stacked++ }
        }
    }
}
$q178Down = 0
foreach ($q178t in $q178R) {
    if (($q178t[2] -eq $q178t[4]) -and ([Math]::Min($q178t[3], $q178t[5]) -le 6050000) -and ([Math]::Max($q178t[3], $q178t[5]) -gt 6500000)) { $q178Down++ }
}
$q178Ok = ($q178Stacked -eq 0) -and ($q178Down -eq 1) -and ($uq178.ok -eq $true) -and ($uq178.steps_done -eq $uq178.steps_total)
Write-Host "Q-178 q178 $q178Ok $($uq178.steps_done) / $($uq178.steps_total) stacked $q178Stacked down $q178Down"
$sheetsOk = $sheetsOk -and $q178Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q178Ok'
# QUEUE Q-146: viewcfg1 / viewcfg2 - View Configuration (own config folder): run 1 stores "My Configuration 1" with the
# bottom layer #00FF00, Polygons 70 % and the board area background #102030 (view_configurations.json, chosen); run 2
# (a new process) found it again and deleted it - Standard 2D chosen, no own configuration left
$uvc1 = Read-Json (Join-Path $Out "ui_script_viewcfg1.json")
$uvc2 = Read-Json (Join-Path $Out "ui_script_viewcfg2.json")
$vc1 = Read-Json (Join-Path $Out "viewcfg_after1.json")
$vc2 = Read-Json (Join-Path $Out "viewcfg_after2.json")
$vcMine = $null
if ($vc1.user) { $vcMine = $vc1.user."My Configuration 1" }
$vcUser2 = @()
if ($vc2.user) { $vcUser2 = @($vc2.user.PSObject.Properties) }
$viewcfgOk = ($vc1.active -eq "My Configuration 1") -and ($null -ne $vcMine) -and
    ((@($vcMine.layer_colors."Bottom Layer") -join ",") -eq "0,255,0") -and
    ($vcMine.objects.Polygons.transparency -eq 70) -and
    ((@($vcMine.system_colors.Background) -join ",") -eq "16,32,48") -and
    ($vc2.active -eq "Standard 2D") -and ($vcUser2.Count -eq 0) -and
    ($uvc1.ok -eq $true) -and ($uvc1.steps_done -eq $uvc1.steps_total) -and ($uvc2.ok -eq $true) -and ($uvc2.steps_done -eq $uvc2.steps_total)
Write-Host "Q-146 viewcfg $viewcfgOk $($uvc1.steps_done) / $($uvc1.steps_total) $($uvc2.steps_done) / $($uvc2.steps_total) stored $($vc1.active) $($vc2.active)"
$sheetsOk = $sheetsOk -and $viewcfgOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $viewcfgOk'
# QUEUE Q-232 ph1: viewcfgtab1 / viewcfgtab2 - View Configuration is a dock tab: run 1 (L, Multi-Layer off = one layer
# less drawn, tab dragged below Properties) stored a layout.json holding the ViewConfiguration tab; run 2 (a new process)
# found it below Properties again
$uvt1 = Read-Json (Join-Path $Out "ui_script_viewcfgtab1.json")
$uvt2 = Read-Json (Join-Path $Out "ui_script_viewcfgtab2.json")
$vtPath = Join-Path $Out "viewcfgtab_layout1.json"
$vtTab = (Test-Path $vtPath) -and ((Get-Content -Raw -Encoding UTF8 $vtPath) -match "ViewConfiguration")
$viewcfgtabOk = $vtTab -and ($uvt1.ok -eq $true) -and ($uvt1.steps_done -eq $uvt1.steps_total) -and ($uvt2.ok -eq $true) -and ($uvt2.steps_done -eq $uvt2.steps_total)
Write-Host "Q-232 viewcfgtab $viewcfgtabOk $($uvt1.steps_done) / $($uvt1.steps_total) $($uvt2.steps_done) / $($uvt2.steps_total) stored tab $vtTab"
$sheetsOk = $sheetsOk -and $viewcfgtabOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $viewcfgtabOk'
# QUEUE Q-232 ph2: nativewin - Messages and Child.SchDoc moved into native windows of their own by the tab menu and
# back from inside those windows (two windows, then none); the layout stays valid
$unw = Read-Json (Join-Path $Out "ui_script_nativewin.json")
$nativewinOk = ($unw.ok -eq $true) -and ($unw.steps_done -eq $unw.steps_total)
Write-Host "Q-232 nativewin $nativewinOk $($unw.steps_done) / $($unw.steps_total)"
$sheetsOk = $sheetsOk -and $nativewinOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $nativewinOk'
# QUEUE Q-232 ph3: winlayout1 / winlayout2 - layout version 2: run 1 moved Messages + View Configuration into one native
# window (700 x 500) and stored a layout.json version 2 holding that window; run 2 (a new process) found the window with
# both tabs and the size, F4 hid and showed it, View > Reset Layout closed it
$uwl1 = Read-Json (Join-Path $Out "ui_script_winlayout1.json")
$uwl2 = Read-Json (Join-Path $Out "ui_script_winlayout2.json")
$wlPath = Join-Path $Out "winlayout_layout1.json"
$wlV2 = $false
if (Test-Path $wlPath) {
    try {
        $wl = Get-Content -Raw -Encoding UTF8 $wlPath | ConvertFrom-Json
        $wlV2 = ($wl.version -eq 2) -and (@($wl.windows).Count -eq 1) -and ((Get-Content -Raw -Encoding UTF8 $wlPath) -match "ViewConfiguration")
    } catch { $wlV2 = $false }
}
$winlayoutOk = $wlV2 -and ($uwl1.ok -eq $true) -and ($uwl1.steps_done -eq $uwl1.steps_total) -and ($uwl2.ok -eq $true) -and ($uwl2.steps_done -eq $uwl2.steps_total)
Write-Host "Q-232 winlayout $winlayoutOk $($uwl1.steps_done) / $($uwl1.steps_total) $($uwl2.steps_done) / $($uwl2.steps_total) stored v2 window $wlV2"
$sheetsOk = $sheetsOk -and $winlayoutOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $winlayoutOk'
# QUEUE Q-232 ph4: toolwin - Preferences, the rules editor and Find Similar Objects opened as native tool windows (one
# more each, own tree), one existing check in each, closed by Esc and by x; Save Changes stayed in the main window
$utw = Read-Json (Join-Path $Out "ui_script_toolwin.json")
$toolwinOk = ($utw.ok -eq $true) -and ($utw.steps_done -eq $utw.steps_total)
Write-Host "Q-232 toolwin $toolwinOk $($utw.steps_done) / $($utw.steps_total)"
$sheetsOk = $sheetsOk -and $toolwinOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $toolwinOk'
# toolwinsize - native tool windows keep their size and their buttons (Place Part after OK, Annotate and its change order)
$utws = Read-Json (Join-Path $Out "ui_script_toolwinsize.json")
$toolwinsizeOk = ($utws.ok -eq $true) -and ($utws.steps_done -eq $utws.steps_total)
Write-Host "toolwinsize $toolwinsizeOk $($utws.steps_done) / $($utws.steps_total)"
$sheetsOk = $sheetsOk -and $toolwinsizeOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $toolwinsizeOk'
# QUEUE Q-216 ph2: hlnew - a harness library made in the installed app by keyboard (File > New > Harness Library...,
# four rows, Ctrl+S, Undo of a further row, Esc in a cell, Ctrl+F4, reopened): Syn.TrHlib in the sample folder equals the
# expected text once its 9 IDs (library, 4 rows, the family in 3 rows, the contact in the housing) are masked (sha256)
$uhl = Read-Json (Join-Path $Out "ui_script_hlnew.json")
$hlPath = Join-Path (Join-Path $Out "sample_hlnew") "Syn.TrHlib"
$hlText = ""; if (Test-Path $hlPath) { $hlText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($hlPath)) }
$hlRx = '"(hlb|fam|hsg|ctc|bmp)_[0-9a-f]{32}"'
$hlIds = [regex]::Matches($hlText, $hlRx).Count
$hlMasked = [regex]::Replace($hlText, $hlRx, '"$1_*"')
$hlSha = [System.Security.Cryptography.SHA256]::Create()
$hlHex = ($hlSha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($hlMasked)) | ForEach-Object { $_.ToString('x2') }) -join ''
$hlSame = $hlHex -eq '398868b3605334b5d2886072358fd788cc3fd2f5b5c3a496cb6ffaf336c638f7'
$hlnewOk = ($hlIds -eq 9) -and $hlSame -and ($uhl.ok -eq $true) -and ($uhl.steps_done -eq $uhl.steps_total)
Write-Host "Q-216 hlnew $hlnewOk $($uhl.steps_done) / $($uhl.steps_total) ids $hlIds same text $hlSame"
$sheetsOk = $sheetsOk -and $hlnewOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $hlnewOk'
# QUEUE Q-257: hlmenu - the menus of a focused harness library tab in the installed app (Edit > Undo / Redo Add Family,
# File > Save, File > Save All with no project open, both disabled afterwards): Men.TrHlib holds the families SYN-M1, SYN-M2
$uhmn = Read-Json (Join-Path $Out "ui_script_hlmenu.json")
$hmnPath = Join-Path (Join-Path $Out "sample_hlmenu") "Men.TrHlib"
$hmnFams = ""
if (Test-Path $hmnPath) { try { $hmnFams = ((([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($hmnPath))) | ConvertFrom-Json).families | ForEach-Object { $_.name } | Sort-Object) -join "," } catch { $hmnFams = "" } }
$hlmenuOk = ($hmnFams -eq "SYN-M1,SYN-M2") -and ($uhmn.ok -eq $true) -and ($uhmn.steps_done -eq $uhmn.steps_total)
Write-Host "Q-257 hlmenu $hlmenuOk $($uhmn.steps_done) / $($uhmn.steps_total) families $hmnFams"
$sheetsOk = $sheetsOk -and $hlmenuOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $hlmenuOk'
# QUEUE Q-351: freeclose - an assembly and a harness library close from Projects > Free Documents and by Window > Close
# All (saved: one board, the family SYN-F1; the sheet answered with Don't Save keeps its note); folderclose - Close All
# of the panel's folders (the library answered with Don't Save has no family)
$ufrc = Read-Json (Join-Path $Out "ui_script_freeclose.json")
$ufoc = Read-Json (Join-Path $Out "ui_script_folderclose.json")
$fcDir = Join-Path $Out "sample_freeclose"
$fcAsm = Join-Path (Join-Path $fcDir "Sys") "Sys.TrMbd"
$fcLib = Join-Path $fcDir "Loose.TrHlib"
$foLib = Join-Path (Join-Path $Out "sample_folderclose") "Loose.TrHlib"
$fcBoards = -1; $fcFams = "?"; $foFams = -1
if (Test-Path $fcAsm) { try { $fcBoards = @((([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($fcAsm))) | ConvertFrom-Json).boards | Where-Object { $_ }).Count } catch { $fcBoards = -1 } }
if (Test-Path $fcLib) { try { $fcFams = ((([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($fcLib))) | ConvertFrom-Json).families | ForEach-Object { $_.name }) -join "," } catch { $fcFams = "?" } }
if (Test-Path $foLib) { try { $foFams = @((([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($foLib))) | ConvertFrom-Json).families | Where-Object { $_ }).Count } catch { $foFams = -1 } }
$fcText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $fcDir "Child.SchDoc")))
$fcRec = ($fcText -split "\|RECORD=28\|")[1]
if ($fcRec) { $fcRec = ($fcRec -split [char]0)[0] }
$freecloseOk = ($fcBoards -eq 1) -and ($fcFams -eq "SYN-F1") -and ($fcRec -match "Location\.X=600") -and ($ufrc.ok -eq $true) -and ($ufrc.steps_done -eq $ufrc.steps_total)
$foldercloseOk = ($foFams -eq 0) -and ($ufoc.ok -eq $true) -and ($ufoc.steps_done -eq $ufoc.steps_total)
Write-Host "Q-351 freeclose $freecloseOk $($ufrc.steps_done) / $($ufrc.steps_total) boards $fcBoards families $fcFams folderclose $foldercloseOk $($ufoc.steps_done) / $($ufoc.steps_total)"
$sheetsOk = $sheetsOk -and $freecloseOk -and $foldercloseOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $freecloseOk -and $foldercloseOk'
# QUEUE Q-216 ph3: hlmate - Tools > Preferences... > Harness Libraries gets the sample Syn.TrHlib (path field, Add Library,
# OK); on the synthetic KiCad board J1 (MPN SYN-B2) shows its family and the verified / suggested housings in Properties,
# J2 (MPN in no table) "unknown family"; the board file is only read (sha256 of the fixture text as THIS script writes
# it: Set-Content ends every line with CRLF, so the hash differs from install_test.sh's LF text - CI fix, desktop
# 45938243379 windows)
$uhm = Read-Json (Join-Path $Out "ui_script_hlmate.json")
$hmPcb = Join-Path (Join-Path $Out "sample_hlmate") "demo.kicad_pcb"
$hmSame = $false
if (Test-Path $hmPcb) { $hmSame = (($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($hmPcb)) | ForEach-Object { $_.ToString('x2') }) -join '') -eq 'acf6bb83182bfcf6bba13066c22151c0f6643a645964f3321efbaca4596a78fe' }
$hlmateOk = $hmSame -and ($uhm.ok -eq $true) -and ($uhm.steps_done -eq $uhm.steps_total)
Write-Host "Q-216 hlmate $hlmateOk $($uhm.steps_done) / $($uhm.steps_total) board unchanged $hmSame"
$sheetsOk = $sheetsOk -and $hlmateOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $hlmateOk'
# QUEUE Q-215 ph2: mbnew - a multi-board assembly made in the installed app (File > New > Project... > Multi-board,
# Assembly > Add Board Project... twice with the synthetic KiCad project, Undo / Redo of the second board, File > Save,
# Ctrl+F4, reopened): Sys\Sys.TrMbd equals the expected text once its 3 IDs (assembly, two boards) are masked and the two
# designators MB1 / MB2 (rows are written in ID order) are read as a set; no .PrjMbd is written; the board project files
# are only read (sha256 of the fixture texts as THIS script writes them: Set-Content ends every line with CRLF, so the
# hashes differ from install_test.sh's LF texts)
$umb = Read-Json (Join-Path $Out "ui_script_mbnew.json")
$mbDir = Join-Path $Out "sample_mbnew"
$mbPath = Join-Path (Join-Path $mbDir "Sys") "Sys.TrMbd"
$mbText = ""; if (Test-Path $mbPath) { $mbText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mbPath)) }
$mbRx = '"(asm|brd)_[0-9a-f]{32}"'
$mbIdList = @([regex]::Matches($mbText, $mbRx) | ForEach-Object { $_.Value })
$mbIds = $mbIdList.Count
$mbUnique = @($mbIdList | Sort-Object -Unique).Count
$mbDes = (@([regex]::Matches($mbText, '"designator": "([^"]*)"') | ForEach-Object { $_.Groups[1].Value }) | Sort-Object) -join ","
$mbMasked = [regex]::Replace($mbText, $mbRx, '"$1_*"')
$mbMasked = [regex]::Replace($mbMasked, '"designator": "MB[12]"', '"designator": "MB?"')
$mbHex = ($hlSha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($mbMasked)) | ForEach-Object { $_.ToString('x2') }) -join ''
$mbSame = $mbHex -eq 'f5363a24356719b8cb7dc8cae306b74931c57c8d9d0c3e2c989bfec9e3438612'
$mbPro = Join-Path $mbDir "demo.kicad_pro"
$mbPcb = Join-Path $mbDir "demo.kicad_pcb"
$mbReadOnly = $false
if ((Test-Path $mbPro) -and (Test-Path $mbPcb)) {
  $mbProHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mbPro)) | ForEach-Object { $_.ToString('x2') }) -join ''
  $mbPcbHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mbPcb)) | ForEach-Object { $_.ToString('x2') }) -join ''
  $mbReadOnly = ($mbProHex -eq 'ebf215df62900597b1cf37008c6ea8cdf938a7f3d15699cafb81da1a1d7af811') -and ($mbPcbHex -eq 'acf6bb83182bfcf6bba13066c22151c0f6643a645964f3321efbaca4596a78fe')
}
$mbNoOrig = -not (Test-Path (Join-Path (Join-Path $mbDir "Sys") "Sys.PrjMbd"))
$mbnewOk = ($mbIds -eq 3) -and ($mbUnique -eq 3) -and ($mbDes -eq "MB1,MB2") -and $mbSame -and $mbReadOnly -and $mbNoOrig -and ($umb.ok -eq $true) -and ($umb.steps_done -eq $umb.steps_total)
Write-Host "Q-215 mbnew $mbnewOk $($umb.steps_done) / $($umb.steps_total) ids $mbIds designators $mbDes same text $mbSame boards unchanged $mbReadOnly"
$sheetsOk = $sheetsOk -and $mbnewOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbnewOk'
# QUEUE Q-297: mbbrowse - Add Board Project without typing: the open / recent KiCad project added with ONE click on its
# row, Browse... in a ui-script off with the reason, File > Save: Sys\Sys.TrMbd holds exactly one board MB1 on
# demo.kicad_pro (one board ID), the board project files are only read (same CRLF fixture texts as mbnew)
$umbb = Read-Json (Join-Path $Out "ui_script_mbbrowse.json")
$mbbDir = Join-Path $Out "sample_mbbrowse"
$mbbPath = Join-Path (Join-Path $mbbDir "Sys") "Sys.TrMbd"
$mbbText = ""; if (Test-Path $mbbPath) { $mbbText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mbbPath)) }
$mbbBrd = @([regex]::Matches($mbbText, '"brd_[0-9a-f]{32}"')).Count
$mbbDes = (@([regex]::Matches($mbbText, '"designator": "([^"]*)"') | ForEach-Object { $_.Groups[1].Value })) -join ","
$mbbPro = Join-Path $mbbDir "demo.kicad_pro"
$mbbPcb = Join-Path $mbbDir "demo.kicad_pcb"
$mbbReadOnly = $false
if ((Test-Path $mbbPro) -and (Test-Path $mbbPcb)) {
  $mbbProHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mbbPro)) | ForEach-Object { $_.ToString('x2') }) -join ''
  $mbbPcbHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mbbPcb)) | ForEach-Object { $_.ToString('x2') }) -join ''
  $mbbReadOnly = ($mbbProHex -eq 'ebf215df62900597b1cf37008c6ea8cdf938a7f3d15699cafb81da1a1d7af811') -and ($mbbPcbHex -eq 'acf6bb83182bfcf6bba13066c22151c0f6643a645964f3321efbaca4596a78fe')
}
$mbbrowseOk = ($mbbBrd -eq 1) -and ($mbbDes -eq "MB1") -and $mbbText.Contains("demo.kicad_pro") -and $mbbReadOnly -and ($umbb.ok -eq $true) -and ($umbb.steps_done -eq $umbb.steps_total)
Write-Host "Q-297 mbbrowse $mbbrowseOk $($umbb.steps_done) / $($umbb.steps_total) boards $mbbBrd designators $mbbDes boards unchanged $mbbReadOnly"
$sheetsOk = $sheetsOk -and $mbbrowseOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbbrowseOk'
# QUEUE Q-294: mbmenu - a multi-board assembly found without the manual: Start page > Create Assembly... (window locked
# to an assembly), Ctrl+F4, File > Open Multi-board Assembly... (window, Browse... off in a ui-script) reopens it, File >
# New > Multi-board Assembly... shows the same window: Sys\Sys.TrMbd is an empty assembly named Sys, no Sys.PrjMbd
$umm = Read-Json (Join-Path $Out "ui_script_mbmenu.json")
$mmDir = Join-Path (Join-Path $Out "sample_mbmenu") "Sys"
$mmPath = Join-Path $mmDir "Sys.TrMbd"
$mmText = ""; if (Test-Path $mmPath) { $mmText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mmPath)) }
$mmOkText = $mmText.Contains('"format": "tracetium-assembly"') -and $mmText.Contains('"name": "Sys"') -and (@([regex]::Matches($mmText, '"brd_[0-9a-f]{32}"')).Count -eq 0)
$mmNoOrig = -not (Test-Path (Join-Path $mmDir "Sys.PrjMbd"))
$mbmenuOk = $mmOkText -and $mmNoOrig -and ($umm.ok -eq $true) -and ($umm.steps_done -eq $umm.steps_total)
Write-Host "Q-294 mbmenu $mbmenuOk $($umm.steps_done) / $($umm.steps_total) empty assembly Sys $mmOkText no PrjMbd $mmNoOrig"
$sheetsOk = $sheetsOk -and $mbmenuOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbmenuOk'
# mbstart - a new user's first multi-board assembly: the quick guide, + Import Connectors... with the likely connectors
# ticked and the reason beside each, Open Board Project from the Boards table and from a block (asserted by the script):
# First\First.TrMbd holds the two boards and the three connectors that were ticked, the screenshot is a PNG file, the
# four board project files are only read (the fixture texts of mbconnect, CRLF line ends as THIS script writes them)
$ums = Read-Json (Join-Path $Out "ui_script_mbstart.json")
$msDir = Join-Path $Out "sample_mbstart"
$msPath = Join-Path (Join-Path $msDir "First") "First.TrMbd"
$ms = $null; if (Test-Path $msPath) { try { $ms = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($msPath)) | ConvertFrom-Json } catch { $ms = $null } }
$msBrd = @{}; $msCons = @()
if ($ms) {
  foreach ($b in @($ms.boards)) { if ($b) { $msBrd[[string]$b.id] = [string]$b.designator } }
  foreach ($c in @($ms.connectors)) { if ($c) { $msCons += "$($msBrd[[string]$c.board]):$($c.designator)" } }
}
$msBrdText = (@($msBrd.Values) | Sort-Object) -join ','
$msConsText = (@($msCons) | Sort-Object) -join ','
$msFile = ($msBrdText -ceq 'MB1,MB2') -and ($msConsText -ceq 'MB1:J1,MB2:J1,MB2:J2')
$msShotPath = Join-Path $msDir "mbstart.png"
$msPng = [byte[]]@(); if (Test-Path $msShotPath) { $msPng = [System.IO.File]::ReadAllBytes($msShotPath) }
$msShot = ($msPng.Length -gt 5000) -and ((@($msPng[0..7]) -join ',') -eq '137,80,78,71,13,10,26,10')
$msWant = @{ 'main.kicad_pro' = '16961f2ad7d35912f7b085ebfd9178cdf11d347278eb67fadce320b27377766a'; 'main.kicad_pcb' = '63fcebf90a198911cf0fe58ffec362b08393145b4af8e662b286261eda42736d'; 'psu.kicad_pro' = 'c8e6f3682050e5977ad4cb80ebae00b860902ac4444f367ff2440ab1c142c04f'; 'psu.kicad_pcb' = '9c74097eb8a4bf628622ef7eeac6030ccbb76cdb16d5119cf936fa99c1508c99' }
$msReadOnly = $true
foreach ($msName in $msWant.Keys) {
  $msFx = Join-Path $msDir $msName
  $msHex = ""; if (Test-Path $msFx) { $msHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($msFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($msHex -ne $msWant[$msName]) { $msReadOnly = $false }
}
$mbstartOk = $msFile -and $msShot -and $msReadOnly -and ($ums.ok -eq $true) -and ($ums.steps_done -eq $ums.steps_total)
Write-Host "mbstart $mbstartOk $($ums.steps_done) / $($ums.steps_total) connectors [$msConsText] file $msFile screenshot $msShot boards unchanged $msReadOnly"
$sheetsOk = $sheetsOk -and $mbstartOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbstartOk'
# QUEUE Q-215 ph3: mbconnect - connectors and a Direct connection made in the installed app (Assembly > Import
# Connectors... on the synthetic projects main / psu, click MB1:J1 + Ctrl+click MB2:J1, Assembly > Connect Direct, the
# Pin B pick lists cross pins 1 and 2, File > Save, Ctrl+F4, reopened - the script reads the same pairs from the pick
# lists): Sys\Sys.TrMbd is read with its IDs resolved to names (the lists are written in ID order, IDs are random): two
# boards, the two connector references with the source keys and pins of the board files, one direct connection
# MB1:J1 - MB2:J1 with the pin map 1-2, 2-1, 3-3; every ID has its form and is used once; the four board project files
# are only read (sha256 of the fixture texts as THIS script writes them: Set-Content ends every line with CRLF, so the
# hashes differ from install_test.sh's LF texts)
$umc = Read-Json (Join-Path $Out "ui_script_mbconnect.json")
$mcDir = Join-Path $Out "sample_mbconnect"
$mcPath = Join-Path (Join-Path $mcDir "Sys") "Sys.TrMbd"
$mcText = ""; if (Test-Path $mcPath) { $mcText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mcPath)) }
$mc = $null; try { if ($mcText) { $mc = $mcText | ConvertFrom-Json } } catch { $mc = $null }
$mcBrd = @{}; $mcEnd = @{}
$mcBoards = @(); $mcCons = @(); $mcCnx = @()
if ($mc) {
  foreach ($b in @($mc.boards)) { if ($b) { $mcBrd[[string]$b.id] = [string]$b.designator; $mcBoards += "$($b.designator) $($b.project) $($b.board)" } }
  foreach ($c in @($mc.connectors)) { if ($c) { $mcEnd[[string]$c.id] = "$($mcBrd[[string]$c.board]):$($c.designator)"; $mcCons += "$($mcEnd[[string]$c.id]) $($c.source_key) $(@($c.pins) -join ',')" } }
  foreach ($n in @($mc.connections)) { if ($n) { $mcCnx += "$($n.kind) $($mcEnd[[string]$n.a]) $($mcEnd[[string]$n.b]) $((@($n.pin_map) | ForEach-Object { @($_) -join '-' }) -join ',')" } }
}
$mcBoardsText = (@($mcBoards) | Sort-Object) -join '; '
$mcConsText = (@($mcCons) | Sort-Object) -join '; '
$mcCnxText = @($mcCnx) -join '; '
$mcIdList = @([regex]::Matches($mcText, '"id": "((?:asm|brd|con|cnx)_[0-9a-f]{32})"') | ForEach-Object { $_.Groups[1].Value })
$mcIds = $mcIdList.Count
$mcUnique = @($mcIdList | Sort-Object -Unique).Count
$mcFile = ($mcBoardsText -ceq 'MB1 ../main.kicad_pro main.kicad_pcb; MB2 ../psu.kicad_pro psu.kicad_pcb') -and ($mcConsText -ceq 'MB1:J1 \a1 1,2,3; MB2:J1 \b1 1,2,3') -and ($mcCnxText -ceq 'direct MB1:J1 MB2:J1 1-2,2-1,3-3') -and ($mcIds -eq 6) -and ($mcUnique -eq 6)
$mcWant = @{ 'main.kicad_pro' = '16961f2ad7d35912f7b085ebfd9178cdf11d347278eb67fadce320b27377766a'; 'main.kicad_pcb' = '63fcebf90a198911cf0fe58ffec362b08393145b4af8e662b286261eda42736d'; 'psu.kicad_pro' = 'c8e6f3682050e5977ad4cb80ebae00b860902ac4444f367ff2440ab1c142c04f'; 'psu.kicad_pcb' = '9c74097eb8a4bf628622ef7eeac6030ccbb76cdb16d5119cf936fa99c1508c99' }
$mcReadOnly = $true
foreach ($mcName in $mcWant.Keys) {
  $mcFx = Join-Path $mcDir $mcName
  $mcHex = ""; if (Test-Path $mcFx) { $mcHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mcFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mcHex -ne $mcWant[$mcName]) { $mcReadOnly = $false }
}
$mbconnectOk = $mcFile -and $mcReadOnly -and ($umc.ok -eq $true) -and ($umc.steps_done -eq $umc.steps_total)
Write-Host "Q-215 mbconnect $mbconnectOk $($umc.steps_done) / $($umc.steps_total) connectors [$mcConsText] connections [$mcCnxText] ids $mcIds file $mcFile boards unchanged $mcReadOnly"
$sheetsOk = $sheetsOk -and $mbconnectOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbconnectOk'
# kicad3d - the component models a KiCad board names, in its 3D view: the script reads "2 bodies", "1 bottom bodies" and
# the part whose model file is not there; here: the screenshot of the board with its models is a PNG file and the board
# files are only read (sha256 of the fixture texts as THIS script writes them, CRLF line ends); File > Export > STEP 3D... wrote the board, U1 and U2
$uk3 = Read-Json (Join-Path $Out "ui_script_kicad3d.json")
$k3Dir = Join-Path $Out "sample_kicad3d"
$k3Path = Join-Path $k3Dir "kicad3d.png"
$k3Shot = $false
if (Test-Path -LiteralPath $k3Path) {
  $k3Png = [System.IO.File]::ReadAllBytes($k3Path)
  $k3Shot = ($k3Png.Length -gt 5000) -and ([System.BitConverter]::ToString($k3Png, 0, 8) -eq "89-50-4E-47-0D-0A-1A-0A")
}
$k3Want = @{ 'models.kicad_pcb' = 'fbc3857ccaeda54b7d158612449fe90ab5a0f7e304e20525288b795803b1f4cf'; 'models.kicad_pro' = 'c22cc7aa3ac139ee83cad7713631c57f16186e286f375aee30373d3a8a708dcc' }
$k3ReadOnly = $true
foreach ($k3Name in $k3Want.Keys) {
  $k3Fx = Join-Path $k3Dir $k3Name
  $k3Hex = ""; if (Test-Path $k3Fx) { $k3Hex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($k3Fx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($k3Hex -ne $k3Want[$k3Name]) { $k3ReadOnly = $false }
}
$k3StepF = Join-Path (Join-Path (Join-Path $k3Dir "Project Outputs for models") "STEP") "models.step"
$k3Step = ""; if (Test-Path -LiteralPath $k3StepF) { $k3Step = [System.IO.File]::ReadAllText($k3StepF) }
$k3Parts = ([regex]::Matches($k3Step, "=NEXT_ASSEMBLY_USAGE_OCCURRENCE\(").Count -eq 3) -and $k3Step.Contains("'U1'") -and $k3Step.Contains("'U2'") -and (-not $k3Step.Contains("'U3'"))
$kicad3dOk = $k3Shot -and $k3ReadOnly -and $k3Parts -and ($uk3.ok -eq $true) -and ($uk3.steps_done -eq $uk3.steps_total)
$sheetsOk = $sheetsOk -and $kicad3dOk; Note-Sheets 'install_test.ps1 kicad3dOk'
Write-Host "kicad3d $kicad3dOk $($uk3.steps_done) / $($uk3.steps_total) screenshot=$k3Shot board unchanged=$k3ReadOnly STEP parts=$k3Parts"
# QUEUE Q-215 ph4: mbcheck - Check Assembly in the installed app on the prepared assembly Nine.TrMbd (fixtures: boards
# MB1 = main, MB2 = psu, MB3 = a board project that is not there; six connector references, two direct connections).
# The script opens it with File > Open Project by Path..., presses the tab's Check Assembly button and reads from
# Messages the summary line (7 errors, 1 warning, 1 info - 3 boards, 2 connections, 3 system nets) and, with F3, one row
# of each of the nine finding kinds; the jumps show the pin map of the finding's connection and the System Nets list.
# Here: the check wrote nothing - the five fixture files are byte-identical (sha256 of the texts as THIS script writes
# them: Set-Content ends every line with CRLF, so the hashes differ from install_test.sh's LF texts) and the sample
# folder holds no other file
$umk = Read-Json (Join-Path $Out "ui_script_mbcheck.json")
$mkDir = Join-Path $Out "sample_mbcheck"
$mkWant = @{ 'main.kicad_pro' = '16961f2ad7d35912f7b085ebfd9178cdf11d347278eb67fadce320b27377766a'; 'main.kicad_pcb' = 'bafca14963d981609ee14e61823f395d0c63e1cf017bf2d18d78af032161c256'; 'psu.kicad_pro' = 'c8e6f3682050e5977ad4cb80ebae00b860902ac4444f367ff2440ab1c142c04f'; 'psu.kicad_pcb' = '9f4975591eb265992dec74077259f3d67cb54ba4de7d8b565853dfe610107836'; 'Nine.TrMbd' = '97401394ec4e3323ef9c0696c9179390b60cd3c144da7504a3bc8721098a7063' }
$mkReadOnly = $true
foreach ($mkName in $mkWant.Keys) {
  $mkFx = Join-Path $mkDir $mkName
  $mkHex = ""; if (Test-Path $mkFx) { $mkHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mkFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mkHex -ne $mkWant[$mkName]) { $mkReadOnly = $false }
}
$mkFiles = @(); if (Test-Path $mkDir) { $mkFiles = @(Get-ChildItem -LiteralPath $mkDir -Force | ForEach-Object { $_.Name } | Sort-Object) }
$mkOnly = (($mkFiles -join ',') -ceq ((@($mkWant.Keys) | Sort-Object) -join ','))
$mbcheckOk = $mkReadOnly -and $mkOnly -and ($umk.ok -eq $true) -and ($umk.steps_done -eq $umk.steps_total)
Write-Host "Q-215 mbcheck $mbcheckOk $($umk.steps_done) / $($umk.steps_total) files unchanged $mkReadOnly no other file $mkOnly [$($mkFiles -join ',')]"
$sheetsOk = $sheetsOk -and $mbcheckOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbcheckOk'
# QUEUE Q-215 ph4b: mbblock - the block view of a multi-board assembly in the installed app (File > New > Multi-board
# Assembly... Blk, the empty view's + Add Board Project... and Assembly > Add Board Project... on the synthetic projects
# main / psu, right-click the block MB2 > Import Connectors..., the port MB1:J1 DRAGGED onto the port MB2:J2 = Connect
# Direct, a drop on the connected port refused, Check Assembly -> check marks beside both ports, a click on a mark -> its
# Messages row, System Nets > MB1:GND highlighted, screenshot, ArrowRight moves the block MB2 one grid step, File > Save -
# all asserted by the script; Edit > Undo Connect after the first drop removes the connection and the drag is repeated;
# after the save the tab is closed, the file opened again by path and ArrowRight moves MB2 one more step, File > Save). Here: Blk\Blk.TrMbd read with its IDs resolved to names - two boards with their block
# places (10 pm units: the first move stores the automatic place of MB1 0,0 too; MB2 = 50.8 mm + two 2.54 mm grid
# steps - the second from the place the REOPENED assembly shows, so a place lost on reopening gives 53.34 mm and fails), three connector references, ONE direct connection MB1:J1 - MB2:J2 with the default pin map 1-1, 2-2 (the
# refused drop made none); the screenshot mbblock.png is a PNG file; the four board project files are only read (same
# CRLF fixture texts as mbconnect)
$umq = Read-Json (Join-Path $Out "ui_script_mbblock.json")
$mqDir = Join-Path $Out "sample_mbblock"
$mqPath = Join-Path (Join-Path $mqDir "Blk") "Blk.TrMbd"
$mqText = ""; if (Test-Path $mqPath) { $mqText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mqPath)) }
$mq = $null; try { if ($mqText) { $mq = $mqText | ConvertFrom-Json } } catch { $mq = $null }
$mqBrd = @{}; $mqEnd = @{}
$mqBoards = @(); $mqCons = @(); $mqCnx = @()
if ($mq) {
  foreach ($b in @($mq.boards)) { if ($b) { $mqBrd[[string]$b.id] = [string]$b.designator; $mqBoards += "$($b.designator) $($b.project) $($b.board) $(@($b.block) -join ',')" } }
  foreach ($c in @($mq.connectors)) { if ($c) { $mqEnd[[string]$c.id] = "$($mqBrd[[string]$c.board]):$($c.designator)"; $mqCons += "$($mqEnd[[string]$c.id]) $(@($c.pins) -join ',')" } }
  foreach ($n in @($mq.connections)) { if ($n) { $mqCnx += "$($n.kind) $($mqEnd[[string]$n.a]) $($mqEnd[[string]$n.b]) $((@($n.pin_map) | ForEach-Object { @($_) -join '-' }) -join ',')" } }
}
$mqBoardsText = (@($mqBoards) | Sort-Object) -join '; '
$mqConsText = (@($mqCons) | Sort-Object) -join '; '
$mqCnxText = @($mqCnx) -join '; '
$mqFile = ($mqBoardsText -ceq 'MB1 ../main.kicad_pro main.kicad_pcb 0,0; MB2 ../psu.kicad_pro psu.kicad_pcb 5588000000,0') -and ($mqConsText -ceq 'MB1:J1 1,2,3; MB2:J1 1,2,3; MB2:J2 1,2') -and ($mqCnxText -ceq 'direct MB1:J1 MB2:J2 1-1,2-2')
$mqPngPath = Join-Path $mqDir "mbblock.png"
$mqPng = [byte[]]@(); if (Test-Path $mqPngPath) { $mqPng = [System.IO.File]::ReadAllBytes($mqPngPath) }
$mqShot = ($mqPng.Length -gt 5000) -and ((($mqPng[0..7] | ForEach-Object { $_.ToString('x2') }) -join '') -eq '89504e470d0a1a0a')
$mqWant = @{ 'main.kicad_pro' = '16961f2ad7d35912f7b085ebfd9178cdf11d347278eb67fadce320b27377766a'; 'main.kicad_pcb' = '63fcebf90a198911cf0fe58ffec362b08393145b4af8e662b286261eda42736d'; 'psu.kicad_pro' = 'c8e6f3682050e5977ad4cb80ebae00b860902ac4444f367ff2440ab1c142c04f'; 'psu.kicad_pcb' = '9c74097eb8a4bf628622ef7eeac6030ccbb76cdb16d5119cf936fa99c1508c99' }
$mqReadOnly = $true
foreach ($mqName in $mqWant.Keys) {
  $mqFx = Join-Path $mqDir $mqName
  $mqHex = ""; if (Test-Path $mqFx) { $mqHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mqFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mqHex -ne $mqWant[$mqName]) { $mqReadOnly = $false }
}
$mbblockOk = $mqFile -and $mqShot -and $mqReadOnly -and ($umq.ok -eq $true) -and ($umq.steps_done -eq $umq.steps_total)
Write-Host "Q-215 mbblock $mbblockOk $($umq.steps_done) / $($umq.steps_total) boards [$mqBoardsText] connectors [$mqConsText] connections [$mqCnxText] file $mqFile screenshot $mqShot $($mqPng.Length) boards unchanged $mqReadOnly"
$sheetsOk = $sheetsOk -and $mbblockOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbblockOk'
# QUEUE Q-215 ph5: mb3d - the 3D view of a multi-board assembly in the installed app (File > New > Multi-board
# Assembly... Stack, the boards main / psu added, Show: 3D reads out two boards and the bounds of the files,
# Properties > Placement Z = 20 and Rotate +90 deg about X twice move the bounds as computed, Ctrl+Z takes the last
# quarter turn back and the button makes it again, screenshot, File > Save, the tab closed and the file opened again
# by path shows the same bounds, the keys 2 and 3 and View > Block View / 3D switch the views (Q-525) - all asserted
# by the script). Here: Stack/Stack.TrMbd read - MB1 not placed (origin
# 0, the unit rotation, top side up), MB2 at [0, 0, 20 mm] (10 pm units) turned half a turn about X (rotation rows in
# 1e-9: X kept, Y and Z negated) with the bottom side up; the screenshot mb3d.png is a PNG file; the four board
# project files are only read (the CRLF fixture texts of mbblock)
$um3 = Read-Json (Join-Path $Out "ui_script_mb3d.json")
$m3Dir = Join-Path $Out "sample_mb3d"
$m3Path = Join-Path (Join-Path $m3Dir "Stack") "Stack.TrMbd"
$m3Text = ""; if (Test-Path $m3Path) { $m3Text = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($m3Path)) }
$m3 = $null; try { if ($m3Text) { $m3 = $m3Text | ConvertFrom-Json } } catch { $m3 = $null }
$m3Boards = @()
if ($m3) {
  foreach ($b in @($m3.boards)) { if ($b) { $m3Boards += "$($b.designator) $($b.project) $($b.board) $(@($b.transform.origin) -join ',') $((@($b.transform.rotation) | ForEach-Object { @($_) -join ',' }) -join '/') $($b.side_up)" } }
}
$m3BoardsText = (@($m3Boards) | Sort-Object) -join '; '
$m3File = ($m3BoardsText -ceq 'MB1 ../main.kicad_pro main.kicad_pcb 0,0,0 1000000000,0,0/0,1000000000,0/0,0,1000000000 top; MB2 ../psu.kicad_pro psu.kicad_pcb 0,0,2000000000 1000000000,0,0/0,-1000000000,0/0,0,-1000000000 bottom')
$m3PngPath = Join-Path $m3Dir "mb3d.png"
$m3Png = [byte[]]@(); if (Test-Path $m3PngPath) { $m3Png = [System.IO.File]::ReadAllBytes($m3PngPath) }
$m3Shot = ($m3Png.Length -gt 5000) -and ((($m3Png[0..7] | ForEach-Object { $_.ToString('x2') }) -join '') -eq '89504e470d0a1a0a')
$m3ReadOnly = $true
foreach ($m3Name in $mqWant.Keys) {
  $m3Fx = Join-Path $m3Dir $m3Name
  $m3Hex = ""; if (Test-Path $m3Fx) { $m3Hex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($m3Fx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($m3Hex -ne $mqWant[$m3Name]) { $m3ReadOnly = $false }
}
# Export STEP: both boards as named sub-assemblies of Stack, MB2 placed at Z 20
$m3StepPath = Join-Path (Join-Path (Join-Path (Join-Path $m3Dir "Stack") "Project Outputs for Stack") "STEP") "Stack.step"
$m3StepText = ""; if (Test-Path $m3StepPath) { $m3StepText = [System.IO.File]::ReadAllText($m3StepPath) }
$m3Step = $m3StepText.TrimEnd().EndsWith("END-ISO-10303-21;")
foreach ($m3Part in @("PRODUCT('Stack','Stack'", "PRODUCT('main','main'", "PRODUCT('psu','psu'", "NEXT_ASSEMBLY_USAGE_OCCURRENCE('3','MB1'", "NEXT_ASSEMBLY_USAGE_OCCURRENCE('4','MB2'", "CARTESIAN_POINT('',(0.,0.,20.))")) {
  if (-not $m3StepText.Contains($m3Part)) { $m3Step = $false }
}
# Assembly BOM: equal parts of both boards on one line, each named with its board
$m3BomPath = Join-Path (Join-Path (Join-Path (Join-Path $m3Dir "Stack") "Project Outputs for Stack") "BOM") "Stack BOM.csv"
$m3BomText = ""; if (Test-Path $m3BomPath) { $m3BomText = [System.IO.File]::ReadAllText($m3BomPath) }
$m3BomWant = @("Line,Quantity,Designators,Value,Footprint,KiCadAttr,System,Fitted", "1,1,MB1:J1,V,Header,through_hole,Connector,Yes", '2,3,"MB1:U1, MB2:J1, MB2:J2",V,Header,through_hole,,Yes') -join "`r`n"
$m3Bom = ($m3BomText.TrimEnd() -ceq $m3BomWant) -and (Test-Path ($m3BomPath -replace 'csv$', 'xlsx'))
$mb3dOk = $m3File -and $m3Shot -and $m3Step -and $m3Bom -and $m3ReadOnly -and ($um3.ok -eq $true) -and ($um3.steps_done -eq $um3.steps_total)
Write-Host "Q-215 mb3d $mb3dOk $($um3.steps_done) / $($um3.steps_total) placements [$m3BoardsText] file $m3File screenshot $m3Shot $($m3Png.Length) STEP $m3Step BOM $m3Bom boards unchanged $m3ReadOnly"
$sheetsOk = $sheetsOk -and $mb3dOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mb3dOk'
# QUEUE Q-237: mbstep - with Update on Save the STEP file of an assembly is written by File > Save alone (asserted by
# the script). Here: Stack.step names both boards and has MB2 20 mm up; the choice is kept in the config folder
$umst = Read-Json (Join-Path $Out "ui_script_mbstep.json")
$mstPath = Join-Path (Join-Path (Join-Path (Join-Path (Join-Path $Out "sample_mbstep") "Stack") "Project Outputs for Stack") "STEP") "Stack.step"
$mstText = ""; if (Test-Path $mstPath) { $mstText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mstPath)) }
$mstFile = $mstText.StartsWith('ISO-10303-21;') -and $mstText.Contains("'MB1'") -and $mstText.Contains("'MB2'") -and $mstText.Contains('(0.,0.,20.)')
$mstCfg = Join-Path (Join-Path $Out "mbstep_cfg") "step_live.txt"
$mstKept = $false; if (Test-Path $mstCfg) { $mstKept = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mstCfg)).Contains('Stack.TrMbd') }
$mbstepOk = $mstFile -and $mstKept -and ($umst.ok -eq $true) -and ($umst.steps_done -eq $umst.steps_total)
Write-Host "Q-237 mbstep $mbstepOk $($umst.steps_done) / $($umst.steps_total) file $mstFile $($mstText.Length) kept $mstKept"
$sheetsOk = $sheetsOk -and $mbstepOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbstepOk'
# QUEUE Q-237: mbsolid - the window of the live link to SolidCraft, on a machine without SolidCraft; the package carries
# the plugin (asserted by the script). Here: the choice to follow every save is kept in the config folder; the Fusion
# add-in is where Fusion looks for it (TRACETIUM_AUTODESK_DIR) and names this program
$umso = Read-Json (Join-Path $Out "ui_script_mbsolid.json")
$msoKept = Test-Path (Join-Path (Join-Path $Out "mbsolid_cfg") "solidcraft_live.txt")
$msoAdd = Join-Path (Join-Path (Join-Path $Out "autodesk") "FusionAddins") "tracetium_fusion_live"
$msoFusion = (Test-Path (Join-Path $msoAdd "tracetium_fusion_live.py")) -and (Test-Path (Join-Path $msoAdd "tracetium_fusion_live.manifest")) -and (Test-Path (Join-Path $msoAdd "link_core.py")) -and (Test-Path (Join-Path $msoAdd "settings.json"))
if ($msoFusion) { $msoFusion = Test-Path (Read-Json (Join-Path $msoAdd "settings.json")).program }
$mbsolidOk = $msoKept -and $msoFusion -and ($umso.ok -eq $true) -and ($umso.steps_done -eq $umso.steps_total)
Write-Host "Q-237 mbsolid $mbsolidOk $($umso.steps_done) / $($umso.steps_total) kept $msoKept Fusion add-in $msoFusion"
$sheetsOk = $sheetsOk -and $mbsolidOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbsolidOk'
# QUEUE Q-237: mbcollide - two boards of an assembly at the same place are named as a collision under the 3D view,
# 20 mm up there is none, with Stop at Collisions MB2 stops in front of MB1 (all asserted by the script). Here:
# Stack/Stack.TrMbd read - MB1 at the origin, MB2 at [0, 0, 1.51 mm] (10 pm units), neither turned; the screenshot is a
# PNG file; the four board project files are only read (the CRLF fixture texts of mbblock)
$uclash = Read-Json (Join-Path $Out "ui_script_mbcollide.json")
$clashDir = Join-Path $Out "sample_mbcollide"
$clashPath = Join-Path (Join-Path $clashDir "Stack") "Stack.TrMbd"
$clashText = ""; if (Test-Path $clashPath) { $clashText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($clashPath)) }
$clash = $null; try { if ($clashText) { $clash = $clashText | ConvertFrom-Json } } catch { $clash = $null }
$clashBoards = @()
if ($clash) {
  foreach ($b in @($clash.boards)) { if ($b) { $clashBoards += "$($b.designator) $(@($b.transform.origin) -join ',') $((@($b.transform.rotation) | ForEach-Object { @($_) -join ',' }) -join '/')" } }
}
$clashBoardsText = (@($clashBoards) | Sort-Object) -join '; '
$clashFile = ($clashBoardsText -ceq 'MB1 0,0,0 1000000000,0,0/0,1000000000,0/0,0,1000000000; MB2 0,0,151000000 1000000000,0,0/0,1000000000,0/0,0,1000000000')
$clashPngPath = Join-Path $clashDir "mbcollide.png"
$clashPng = [byte[]]@(); if (Test-Path $clashPngPath) { $clashPng = [System.IO.File]::ReadAllBytes($clashPngPath) }
$clashShot = ($clashPng.Length -gt 5000) -and ((($clashPng[0..7] | ForEach-Object { $_.ToString('x2') }) -join '') -eq '89504e470d0a1a0a')
$clashReadOnly = $true
foreach ($clashName in $mqWant.Keys) {
  $clashFx = Join-Path $clashDir $clashName
  $clashHex = ""; if (Test-Path $clashFx) { $clashHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($clashFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($clashHex -ne $mqWant[$clashName]) { $clashReadOnly = $false }
}
$mbcollideOk = $clashFile -and $clashShot -and $clashReadOnly -and ($uclash.ok -eq $true) -and ($uclash.steps_done -eq $uclash.steps_total)
Write-Host "Q-237 mbcollide $mbcollideOk $($uclash.steps_done) / $($uclash.steps_total) placements [$clashBoardsText] file $clashFile screenshot $clashShot $($clashPng.Length) boards unchanged $clashReadOnly"
$sheetsOk = $sheetsOk -and $mbcollideOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbcollideOk'
# Assembly > Put on Connected Board: mbmate - the script opens Stack.TrMbd (a direct connection joins J1 of both
# boards), selects MB2 and puts it on MB1, checks the bounds of the 3D view, takes it back and does it again with the
# button in Properties. Here: the saved placement, worked out by hand - pins 1 to 3 of both J1 at (105, -60),
# (105, -62.54), (105, -65.08) mm, both on the top side, so MB2 is turned half a turn about Y (x -> 210 - x, y kept);
# its top face at 1.6 + 10 mm faces down: Z = 1.6 + 10 + 1.6; the board files are only read (CRLF fixture texts)
$ummt = Read-Json (Join-Path $Out "ui_script_mbmate.json")
$mmtDir = Join-Path $Out "sample_mbmate"
$mmtPath = Join-Path $mmtDir "Stack.TrMbd"
$mmtText = ""; if (Test-Path $mmtPath) { $mmtText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mmtPath)) }
$mmt = $null; try { if ($mmtText) { $mmt = $mmtText | ConvertFrom-Json } } catch { $mmt = $null }
$mmtBoards = @()
if ($mmt) {
  foreach ($b in @($mmt.boards)) { if ($b) { $mmtBoards += "$($b.designator) $(@($b.transform.origin) -join ',') $((@($b.transform.rotation) | ForEach-Object { @($_) -join ',' }) -join '/') $($b.side_up)" } }
}
$mmtBoardsText = (@($mmtBoards) | Sort-Object) -join '; '
$mmtFile = ($mmtBoardsText -ceq 'MB1 0,0,0 1000000000,0,0/0,1000000000,0/0,0,1000000000 top; MB2 21000000000,0,1320000000 -1000000000,0,0/0,1000000000,0/0,0,-1000000000 bottom')
$mmtReadOnly = $true
foreach ($mmtName in $mqWant.Keys) {
  $mmtFx = Join-Path $mmtDir $mmtName
  $mmtHex = ""; if (Test-Path $mmtFx) { $mmtHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mmtFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mmtHex -ne $mqWant[$mmtName]) { $mmtReadOnly = $false }
}
$mbmateOk = $mmtFile -and $mmtReadOnly -and ($ummt.ok -eq $true) -and ($ummt.steps_done -eq $ummt.steps_total)
Write-Host "mbmate $mbmateOk $($ummt.steps_done) / $($ummt.steps_total) placements [$mmtBoardsText] file $mmtFile boards unchanged $mmtReadOnly"
$sheetsOk = $sheetsOk -and $mbmateOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbmateOk'
# QUEUE Q-262: autosave_assembly, then autosave_assembly_recover - a new assembly Rec with the board MB1 = main added and
# not saved is auto-saved with no project open, the program is killed, opening Rec.TrMbd offers the copy and Restore
# puts it in place. Here: Rec/Rec.TrMbd holds exactly MB1, the replaced file is kept with no board, no copy is left and
# the board project files are only read
$umr1 = Read-Json (Join-Path $Out "ui_script_autosave_assembly.json")
$umr2 = Read-Json (Join-Path $Out "ui_script_autosave_assembly_recover.json")
$mrDir = Join-Path $Out "sample_mbrec"
$mrRec = Join-Path (Join-Path $mrDir "Rec") ".tracetium-recovery"
function MbRec-Boards([string]$Path) {
  if (-not (Test-Path -LiteralPath $Path)) { return "missing" }
  try { $a = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($Path)) | ConvertFrom-Json } catch { return "unreadable" }
  $t = @(); foreach ($b in @($a.boards)) { if ($b) { $t += "$($b.designator) $($b.project) $($b.board)" } }
  return "boards: " + ($t -join '; ')
}
$mrReadOnly = $true
foreach ($mrName in @("main.kicad_pro", "main.kicad_pcb")) {
  $mrFx = Join-Path $mrDir $mrName
  $mrHex = ""; if (Test-Path $mrFx) { $mrHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mrFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mrHex -ne $mqWant[$mrName]) { $mrReadOnly = $false }
}
$mrFiles = @(
  ((MbRec-Boards (Join-Path (Join-Path $mrDir "Rec") "Rec.TrMbd")) -ceq 'boards: MB1 ../main.kicad_pro main.kicad_pcb'),
  ((MbRec-Boards (Join-Path $mrRec "Rec.TrMbd.before-restore")) -ceq 'boards: '),
  (-not (Test-Path -LiteralPath (Join-Path $mrRec "Rec.TrMbd"))),
  $mrReadOnly
)
$mbrecOk = ($umr1.ok -eq $true) -and ($umr1.steps_done -eq $umr1.steps_total) -and ($umr2.ok -eq $true) -and ($umr2.steps_done -eq $umr2.steps_total) -and (@($mrFiles | Where-Object { $_ -ne $true }).Count -eq 0)
Write-Host "Q-262 autosave_assembly $mbrecOk $($umr1.steps_done)/$($umr1.steps_total) $($umr2.steps_done)/$($umr2.steps_total) restored, backup, no copy, boards unchanged $mrFiles"
$sheetsOk = $sheetsOk -and $mbrecOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbrecOk'
# Assembly > Connect with Harness: mbharn - the script opens Stack.TrMbd, puts a harness in the place of the direct
# connection between J1 of both boards, adds the same harness file once more and removes that entry. Here: the saved
# assembly has no connection and one harness W1 plugged into both connectors; its file has the connectors P1 and P2 and
# one wire for each pin, from P1 to P2, named after the nets of MB1, all of 0.35 mm2 and the first one red as typed in
# the table; the board files are only read (CRLF fixture texts)
$umhn = Read-Json (Join-Path $Out "ui_script_mbharn.json")
$mhnDir = Join-Path $Out "sample_mbharn"
$mhnRead = {
  param($name)
  $path = Join-Path $mhnDir $name
  try { if (Test-Path $path) { return ([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($path)) | ConvertFrom-Json) } } catch { }
  return $null
}
$mhn = & $mhnRead "Stack.TrMbd"
$mhnH = & $mhnRead (Join-Path "Harnesses" "W1.TrHar")
$mhnP = @{}; $mhnB = @{}; $mhnC = @{}
if ($mhnH) { foreach ($x in @($mhnH.connectors)) { if ($x) { $mhnP[$x.id] = $x.designator } } }
if ($mhn) {
  foreach ($x in @($mhn.boards)) { if ($x) { $mhnB[$x.id] = $x.designator } }
  foreach ($x in @($mhn.connectors)) { if ($x) { $mhnC[$x.id] = "$($mhnB[$x.board]):$($x.designator)" } }
}
$mhnUses = @(); $mhnWires = @(); $mhnConnections = -1
if ($mhn) {
  $mhnConnections = @($mhn.connections | Where-Object { $_ }).Count
  foreach ($x in @($mhn.harnesses)) {
    if ($x) {
      $mhnEnds = @(); foreach ($e in @($x.ends)) { if ($e) { $mhnEnds += "$($mhnP[$e[0]])>$($mhnC[$e[1]])" } }
      $mhnUses += "$($x.designator) $($x.file) $((@($mhnEnds) | Sort-Object) -join ',')"
    }
  }
}
if ($mhnH) {
  foreach ($x in @($mhnH.wires)) { if ($x) { $mhnWires += "$($mhnP[$x.from[0]]).$($x.from[1])>$($mhnP[$x.to[0]]).$($x.to[1]) $($x.signal) $($x.colour) $($x.area)" } }
}
$mhnUsesText = (@($mhnUses) | Sort-Object) -join '; '
$mhnWiresText = (@($mhnWires) | Sort-Object) -join '; '
$mhnFile = ($mhnConnections -eq 0) -and ($mhnUsesText -ceq 'W1 Harnesses/W1.TrHar P1>MB1:J1,P2>MB2:J1') -and ($mhnWiresText -ceq 'P1.1>P2.1 VIN red 350000; P1.2>P2.2 GND  350000; P1.3>P2.3 SIG  350000')
$mhnReadOnly = $true
foreach ($mhnName in $mqWant.Keys) {
  $mhnFx = Join-Path $mhnDir $mhnName
  $mhnHex = ""; if (Test-Path $mhnFx) { $mhnHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mhnFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mhnHex -ne $mqWant[$mhnName]) { $mhnReadOnly = $false }
}
# the cable led by hand: one route with one point, its Z the typed 40 mm
$mhnVia = @()
if ($mhn) { foreach ($x in @($mhn.harnesses)) { if ($x) { foreach ($r in @($x.routes)) { if ($r) { foreach ($q in @($r.via)) { if ($q) { $mhnVia += "$($q[2])" } } } } } } }
$mhnRoute = ((@($mhnVia)) -join ',') -ceq '4000000000'
# Take Lengths from 3D: every wire is as long as a whole number of mm, longer than the 20 mm for its ends; Wire List: a
# line for each wire with that length, and the parts: 2 housings, 6 contacts, the metres of the red and the other wires
$mhnLong = @(); $mhnLongOk = $true
if ($mhnH) {
  foreach ($x in (@($mhnH.wires) | Where-Object { $_ } | Sort-Object { [int]$_.from[1] })) {
    $mhnV = [long]$x.length
    if (($mhnV -le 2000000000) -or ($mhnV % 100000000 -ne 0)) { $mhnLongOk = $false }
    $mhnLong += "$([long]($mhnV / 100000000))"
  }
}
$mhnCsv = {
  param($name)
  $path = Join-Path (Join-Path (Join-Path $mhnDir "Project Outputs for Stack") "Wire List") $name
  if (Test-Path $path) { return (([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($path)) -split "`r`n") | Where-Object { $_ } | Select-Object -Skip 1) }
  return @()
}
$mhnList = @(& $mhnCsv "Stack Wire List.csv" | ConvertFrom-Csv -Header h, from, into1, net1, to, into2, net2, signal, colour, area, dia, len, part, maker, note)
$mhnPart = @(& $mhnCsv "Stack Harness Parts.csv" | ConvertFrom-Csv -Header kind, part, maker, what, n, unit, h)
$mhnListText = (@($mhnList | ForEach-Object { "$($_.h) $($_.from)>$($_.to) $($_.into1)>$($_.into2) $($_.signal) $($_.colour) $($_.area) $($_.len)" }) -join '; ')
$mhnPartText = (@($mhnPart | ForEach-Object { "$($_.kind) $($_.what) $(if ($_.unit -eq 'pcs') { $_.n }) $($_.unit) $($_.h)" }) -join '; ')
$mhnTables = $false
if ($mhnLong.Count -eq 3) {
  $mhnTables = $mhnLongOk -and ($mhnListText -ceq "W1 P1.1>P2.1 MB1:J1>MB2:J1 VIN red 0.35 $($mhnLong[0]); W1 P1.2>P2.2 MB1:J1>MB2:J1 GND  0.35 $($mhnLong[1]); W1 P1.3>P2.3 MB1:J1>MB2:J1 SIG  0.35 $($mhnLong[2])") -and ($mhnPartText -ceq 'Housing 3 cavities 2 pcs W1; Contact  6 pcs W1; Wire 0.35 mm2  m W1; Wire red, 0.35 mm2  m W1')
}
$mbharnOk = $mhnFile -and $mhnRoute -and $mhnTables -and $mhnReadOnly -and ($umhn.ok -eq $true) -and ($umhn.steps_done -eq $umhn.steps_total)
Write-Host "mbharn $mbharnOk $($umhn.steps_done) / $($umhn.steps_total) harnesses [$mhnUsesText] wires [$mhnWiresText] file $mhnFile route [$($mhnVia -join ',')] lengths [$($mhnLong -join ',')] tables $mhnTables boards unchanged $mhnReadOnly"
$sheetsOk = $sheetsOk -and $mbharnOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbharnOk'
# Assembly > Add Mechanical Part: mbpart - the script adds the box of Mechanics/Case.step twice, removes the second
# part and gives the first one a name, a colour, 40 % opacity and the place Z 60 mm. Here: the saved assembly holds that
# one part and still both boards; the board files and the STEP file are only read (CRLF fixture texts)
$umpt = Read-Json (Join-Path $Out "ui_script_mbpart.json")
$mptDir = Join-Path $Out "sample_mbpart"
$mpt = $null
$mptPath = Join-Path $mptDir "Stack.TrMbd"
try { if (Test-Path $mptPath) { $mpt = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($mptPath)) | ConvertFrom-Json } } catch { }
$mptParts = @(); $mptBoards = 0
if ($mpt) {
  $mptBoards = @($mpt.boards | Where-Object { $_ }).Count
  foreach ($x in @($mpt.parts)) { if ($x) { $mptParts += "$($x.designator) $($x.file) $(@($x.transform.origin) -join ',') $($x.colour) $($x.opacity)" } }
}
$mptText = @($mptParts) -join '; '
$mptFile = ($mptBoards -eq 2) -and ($mptText -ceq 'Housing Mechanics/Case.step 0,0,6000000000 #c04020 40')
$mptReadOnly = $true
$mptWant = @{ 'Mechanics/Case.step' = 'eb4f6df5fcff70dc2c0b53096256aabd853dce847877dfb75aa33d18900ca0eb' }
foreach ($mptName in $mqWant.Keys) { $mptWant[$mptName] = $mqWant[$mptName] }
foreach ($mptName in $mptWant.Keys) {
  $mptFx = Join-Path $mptDir $mptName
  $mptHex = ""; if (Test-Path $mptFx) { $mptHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mptFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mptHex -ne $mptWant[$mptName]) { $mptReadOnly = $false }
}
# the part is in both exports: the STEP file has it in the colour of the assembly, the bill of materials as a line
$mptOut = Join-Path $mptDir "Project Outputs for Stack"
$mptStepPath = Join-Path (Join-Path $mptOut "STEP") "Stack.step"
$mptStepText = ""; if (Test-Path $mptStepPath) { $mptStepText = [System.IO.File]::ReadAllText($mptStepPath) }
$mptStep = $mptStepText.TrimEnd().EndsWith("END-ISO-10303-21;")
foreach ($mptWord in @("'MB1'", "'MB2'", "'Housing'", "COLOUR_RGB('',0.7529411764705882,0.25098039215686274,0.12549019607843137)")) {
  if (-not $mptStepText.Contains($mptWord)) { $mptStep = $false }
}
$mptBomPath = Join-Path (Join-Path $mptOut "BOM") "Stack BOM.csv"
$mptBomText = ""; if (Test-Path $mptBomPath) { $mptBomText = [System.IO.File]::ReadAllText($mptBomPath) }
$mptBom = @($mptBomText -split "`r?`n") -ccontains '1,1,Housing,Case,,,,Yes'
$mbpartOk = $mptFile -and $mptReadOnly -and $mptStep -and $mptBom -and ($umpt.ok -eq $true) -and ($umpt.steps_done -eq $umpt.steps_total)
Write-Host "mbpart $mbpartOk $($umpt.steps_done) / $($umpt.steps_total) parts [$mptText] file $mptFile STEP $mptStep BOM $mptBom boards and STEP file unchanged $mptReadOnly"
$sheetsOk = $sheetsOk -and $mbpartOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbpartOk'
# A cable to a mechanical part: mbplug - the script places the box in the middle of the 3D view, puts a connector on it
# with a click there, names it Lead with the pins 1, 2, 3, gives the wire of pin 3 a place of its own and joins it to
# MB1:J1 with Connect with Harness. Here: the saved part has that connector on its top face, the cable leaving upwards,
# and the place of pin 3 (Y 0.3 mm) there too; W1 is plugged into both and has a wire for
# each pin; the board files and the STEP file are only read (CRLF fixture texts)
$umpg = Read-Json (Join-Path $Out "ui_script_mbplug.json")
$mpgDir = Join-Path $Out "sample_mbplug"
$mpgRead = {
  param($name)
  $path = Join-Path $mpgDir $name
  try { if (Test-Path $path) { return ([System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($path)) | ConvertFrom-Json) } } catch { }
  return $null
}
$mpg = & $mpgRead "Stack.TrMbd"
$mpgH = & $mpgRead (Join-Path "Harnesses" "W1.TrHar")
$mpgP = @{}; $mpgB = @{}; $mpgC = @{}; $mpgAt = @(); $mpgTop = $false; $mpgPin = @(); $mpgPinOk = $false
if ($mpgH) { foreach ($x in @($mpgH.connectors)) { if ($x) { $mpgP[$x.id] = $x.designator } } }
if ($mpg) {
  foreach ($x in @($mpg.boards)) { if ($x) { $mpgB[$x.id] = $x.designator } }
  foreach ($x in @($mpg.connectors)) { if ($x) { $mpgC[$x.id] = "$($mpgB[$x.board]):$($x.designator)" } }
  foreach ($x in @($mpg.parts)) {
    if ($x) {
      foreach ($c in @($x.connectors)) {
        if ($c) {
          $mpgC[$c.id] = "$($x.designator):$($c.designator)"
          $mpgAt += "$($c.designator) $(@($c.pins) -join ',') $(@($c.out) -join ',')"
          $mpgTop = ([Math]::Abs([long]$c.at[0]) -le 80000000) -and ([Math]::Abs([long]$c.at[1]) -le 40000000) -and ([long]$c.at[2] -eq 45000000)
          foreach ($r in @($c.places)) {
            if ($r) {
              $mpgPin += "$($r[0]) $(@($r[1]) -join ',')"
              $mpgPinOk = ("$($r[0])" -ceq '3') -and ([Math]::Abs([long]$r[1][0]) -le 80000000) -and ([long]$r[1][1] -eq 30000000) -and ([long]$r[1][2] -eq 45000000)
            }
          }
        }
      }
    }
  }
}
$mpgAtText = @($mpgAt) -join '; '
$mpgPinText = @($mpgPin) -join '; '
$mpgPinOk = $mpgPinOk -and (@($mpgPin).Count -eq 1)
$mpgTop = $mpgTop -and ($mpgAtText -ceq 'Lead 1,2,3 0,0,1000000000')
$mpgUses = @(); $mpgWires = @()
if ($mpg) {
  foreach ($x in @($mpg.harnesses)) {
    if ($x) {
      $mpgEnds = @(); foreach ($e in @($x.ends)) { if ($e) { $mpgEnds += "$($mpgP[$e[0]])>$($mpgC[$e[1]])" } }
      $mpgUses += "$($x.designator) $($x.file) $((@($mpgEnds) | Sort-Object) -join ',')"
    }
  }
}
if ($mpgH) {
  foreach ($x in @($mpgH.wires)) { if ($x) { $mpgWires += "$($mpgP[$x.from[0]]).$($x.from[1])>$($mpgP[$x.to[0]]).$($x.to[1]) $($x.signal)" } }
}
$mpgUsesText = (@($mpgUses) | Sort-Object) -join '; '
$mpgWiresText = (@($mpgWires) | Sort-Object) -join '; '
$mpgFile = ($mpgUsesText -ceq 'W1 Harnesses/W1.TrHar P1>MB1:J1,P2>Case:Lead') -and ($mpgWiresText -ceq 'P1.1>P2.1 VIN; P1.2>P2.2 GND; P1.3>P2.3 SIG')
$mpgReadOnly = $true
foreach ($mpgName in $mptWant.Keys) {
  $mpgFx = Join-Path $mpgDir $mpgName
  $mpgHex = ""; if (Test-Path $mpgFx) { $mpgHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($mpgFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($mpgHex -ne $mptWant[$mpgName]) { $mpgReadOnly = $false }
}
$mbplugOk = $mpgFile -and $mpgTop -and $mpgPinOk -and $mpgReadOnly -and ($umpg.ok -eq $true) -and ($umpg.steps_done -eq $umpg.steps_total)
Write-Host "mbplug $mbplugOk $($umpg.steps_done) / $($umpg.steps_total) harnesses [$mpgUsesText] wires [$mpgWiresText] file $mpgFile connector [$mpgAtText] on top $mpgTop place of pin 3 [$mpgPinText] $mpgPinOk boards and STEP file unchanged $mpgReadOnly"
$sheetsOk = $sheetsOk -and $mbplugOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbplugOk'
# QUEUE Q-237: mbcollide - two boards of an assembly at the same place are named as a collision under the 3D view,
# 20 mm up there is none, with Stop at Collisions MB2 stops in front of MB1 (all asserted by the script). Here:
# Stack/Stack.TrMbd read - MB1 at the origin, MB2 at [0, 0, 1.51 mm] (10 pm units), neither turned; the screenshot is a
# PNG file; the four board project files are only read (the CRLF fixture texts of mbblock)
$uclash = Read-Json (Join-Path $Out "ui_script_mbcollide.json")
$clashDir = Join-Path $Out "sample_mbcollide"
$clashPath = Join-Path (Join-Path $clashDir "Stack") "Stack.TrMbd"
$clashText = ""; if (Test-Path $clashPath) { $clashText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($clashPath)) }
$clash = $null; try { if ($clashText) { $clash = $clashText | ConvertFrom-Json } } catch { $clash = $null }
$clashBoards = @()
if ($clash) {
  foreach ($b in @($clash.boards)) { if ($b) { $clashBoards += "$($b.designator) $(@($b.transform.origin) -join ',') $((@($b.transform.rotation) | ForEach-Object { @($_) -join ',' }) -join '/')" } }
}
$clashBoardsText = (@($clashBoards) | Sort-Object) -join '; '
$clashFile = ($clashBoardsText -ceq 'MB1 0,0,0 1000000000,0,0/0,1000000000,0/0,0,1000000000; MB2 0,0,151000000 1000000000,0,0/0,1000000000,0/0,0,1000000000')
$clashPngPath = Join-Path $clashDir "mbcollide.png"
$clashPng = [byte[]]@(); if (Test-Path $clashPngPath) { $clashPng = [System.IO.File]::ReadAllBytes($clashPngPath) }
$clashShot = ($clashPng.Length -gt 5000) -and ((($clashPng[0..7] | ForEach-Object { $_.ToString('x2') }) -join '') -eq '89504e470d0a1a0a')
$clashReadOnly = $true
foreach ($clashName in $mqWant.Keys) {
  $clashFx = Join-Path $clashDir $clashName
  $clashHex = ""; if (Test-Path $clashFx) { $clashHex = ($hlSha.ComputeHash([System.IO.File]::ReadAllBytes($clashFx)) | ForEach-Object { $_.ToString('x2') }) -join '' }
  if ($clashHex -ne $mqWant[$clashName]) { $clashReadOnly = $false }
}
$mbcollideOk = $clashFile -and $clashShot -and $clashReadOnly -and ($uclash.ok -eq $true) -and ($uclash.steps_done -eq $uclash.steps_total)
Write-Host "Q-237 mbcollide $mbcollideOk $($uclash.steps_done) / $($uclash.steps_total) placements [$clashBoardsText] file $clashFile screenshot $clashShot $($clashPng.Length) boards unchanged $clashReadOnly"
$sheetsOk = $sheetsOk -and $mbcollideOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbcollideOk'
# QUEUE Q-237: mbcable - a cable without room between two boards is named as a collision, with room there is none (both
# asserted by the script). Here: Stack.TrMbd has the harness W1 and MB2 at [5, 0, 40 mm]; the screenshot is a PNG file
$ucable = Read-Json (Join-Path $Out "ui_script_mbcable.json")
$cableDir = Join-Path $Out "sample_mbcable"
$cablePath = Join-Path $cableDir "Stack.TrMbd"
$cableAsm = $null; try { if (Test-Path $cablePath) { $cableAsm = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($cablePath)) | ConvertFrom-Json } } catch { $cableAsm = $null }
$cableAt = ""; $cableNames = ""
if ($cableAsm) {
  foreach ($b in @($cableAsm.boards)) { if ($b -and ($b.designator -ceq 'MB2')) { $cableAt = @($b.transform.origin) -join ',' } }
  $cableNames = (@($cableAsm.harnesses) | ForEach-Object { $_.designator }) -join ','
}
$cableFile = ($cableAt -ceq '500000000,0,4000000000') -and ($cableNames -ceq 'W1')
$cablePngPath = Join-Path $cableDir "mbcable.png"
$cablePng = [byte[]]@(); if (Test-Path $cablePngPath) { $cablePng = [System.IO.File]::ReadAllBytes($cablePngPath) }
$cableShot = ($cablePng.Length -gt 5000) -and ((($cablePng[0..7] | ForEach-Object { $_.ToString('x2') }) -join '') -eq '89504e470d0a1a0a')
$mbcableOk = $cableFile -and $cableShot -and ($ucable.ok -eq $true) -and ($ucable.steps_done -eq $ucable.steps_total)
Write-Host "Q-237 mbcable $mbcableOk $($ucable.steps_done) / $($ucable.steps_total) MB2 [$cableAt] harnesses [$cableNames] file $cableFile screenshot $cableShot $($cablePng.Length)"
$sheetsOk = $sheetsOk -and $mbcableOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $mbcableOk'
# QUEUE R-Q-115 (review S1-1): rq115 - the via placed with 0.65 / 0.35 mm typed is saved with exactly those sizes:
# x / y (1000, 401.5748) mil (the click on the 0.1 mm snap grid), diameter 255906, hole 137795 (1e-4 mil)
$urq115 = Read-Json (Join-Path $Out "ui_script_rq115.json")
$rq115B = [System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_rq115") "Demo.PcbDoc"))
$rq115S = [System.Text.Encoding]::GetEncoding(28591).GetString($rq115B)
$rq115P = Get-I32Pattern @(10000000, 4015748, 255906, 137795)
$rq115N = 0; $rq115I = $rq115S.IndexOf($rq115P, [System.StringComparison]::Ordinal)
while ($rq115I -ge 0) { $rq115N++; $rq115I = $rq115S.IndexOf($rq115P, $rq115I + 1, [System.StringComparison]::Ordinal) }
$rq115Ok = ($rq115N -eq 1) -and ($urq115.ok -eq $true) -and ($urq115.steps_done -eq $urq115.steps_total)
Write-Host "R-Q-115 rq115 $rq115Ok $($urq115.steps_done) / $($urq115.steps_total) via $rq115N"
$sheetsOk = $sheetsOk -and $rq115Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq115Ok'
# QUEUE R-Q-126 (review S1-1): rq126 - the saved board record has 7 corners (VX0-VX7, no VX8) with the chamfer
# (0,5)-(5,0) mm and the 5 mm square off the lower-right corner ((35,5) and (40,5) mm); the region turned into a
# Polygon Cutout is on BOTTOM (KIND=1), none is left on TOPOVERLAY; the exploded pour: at least 10 Tracks6 and at most 60
# Regions6 records
$urq126 = Read-Json (Join-Path $Out "ui_script_rq126.json")
$rq126Doc = Join-Path (Join-Path $Out "sample_rq126") "Demo.PcbDoc"
$rq126Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream $rq126Doc "Board6/Data"))
$rq126G = Get-CfbStream $rq126Doc "Regions6/Data"
if ($null -eq $rq126G) { $rq126G = [byte[]]@() }
$rq126Reg = [System.Text.Encoding]::GetEncoding(28591).GetString($rq126G)
$rq126Saved = $rq126Board.Contains("|VX7=") -and (-not $rq126Board.Contains("|VX8="))
foreach ($rq126V in @(@("0mil", "196.8504mil"), @("196.8504mil", "0mil"), @("1377.9528mil", "196.8504mil"), @("1574.8031mil", "196.8504mil"))) {
    $rq126Saved = $rq126Saved -and [regex]::IsMatch($rq126Board, '\|VX(\d+)=' + [regex]::Escape($rq126V[0]) + '\|VY\1=' + [regex]::Escape($rq126V[1]) + '\|')
}
$rq126Saved = $rq126Saved -and $rq126Reg.Contains("V7_LAYER=BOTTOM|NAME= |KIND=1|") -and (-not $rq126Reg.Contains("V7_LAYER=TOPOVERLAY"))
$rq126Counts = @()
foreach ($rq126St in @("Tracks6/Data", "Regions6/Data")) {
    $rq126A = Get-CfbStream $rq126Doc $rq126St
    if ($null -eq $rq126A) { $rq126A = [byte[]]@() }
    $rq126N = 0; $rq126I = 0
    while ($rq126I + 5 -le $rq126A.Length) {
        $rq126N++
        $rq126I += 5 + [System.BitConverter]::ToUInt32($rq126A, $rq126I + 1)
    }
    $rq126Counts += $rq126N
}
$rq126Ok = $rq126Saved -and ($rq126Counts[0] -ge 10) -and ($rq126Counts[1] -le 60) -and ($urq126.ok -eq $true) -and ($urq126.steps_done -eq $urq126.steps_total)
Write-Host "R-Q-126 rq126 $rq126Ok $($urq126.steps_done) / $($urq126.steps_total) $rq126Saved tracks $($rq126Counts[0]) regions $($rq126Counts[1])"
$sheetsOk = $sheetsOk -and $rq126Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq126Ok'
# QUEUE R-Q-136 (review S1-1): rq136 - with Selection Filter "Other" off the press-drag did not move the guide: the
# saved board record has guide 0 vertical at x = 20 mm (787.4016mil) and no second guide
$urq136 = Read-Json (Join-Path $Out "ui_script_rq136.json")
$rq136Board = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_rq136") "Demo.PcbDoc") "Board6/Data"))
$rq136Saved = $rq136Board.Contains("|GU0_X1=787.4016mil|GU0_Y1=-99999mil|GU0_X2=787.4016mil|GU0_Y2=99999mil|") -and (-not $rq136Board.Contains("|GU1_"))
$rq136Ok = $rq136Saved -and ($urq136.ok -eq $true) -and ($urq136.steps_done -eq $urq136.steps_total)
Write-Host "R-Q-136 rq136 $rq136Ok $($urq136.steps_done) / $($urq136.steps_total) $rq136Saved"
$sheetsOk = $sheetsOk -and $rq136Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $rq136Ok'
# QUEUE Q-134: q134 - the saved Child.SchDoc has the net label at R1 pin 1 (300,400) saying GND and the one at pin 2
# (500,200) saying SIG (swapped back by the net-label method), no power port / port left; the project file has
# PinSwapBy_Pin=0
$uq134 = Read-Json (Join-Path $Out "ui_script_q134.json")
$q134Sch = [System.Text.Encoding]::GetEncoding(28591).GetString((Get-CfbStream (Join-Path (Join-Path $Out "sample_q134") "Child.SchDoc") "FileHeader"))
$q134Prj = [System.IO.File]::ReadAllText((Join-Path (Join-Path $Out "sample_q134") "Demo.PrjPcb"))
$q134Saved = [regex]::IsMatch($q134Sch, '\|RECORD=25\|[^\x00]*Location\.X=300\|Location\.Y=400\|[^\x00]*Text=GND\|') -and
  [regex]::IsMatch($q134Sch, '\|RECORD=25\|[^\x00]*Location\.X=500\|Location\.Y=200\|[^\x00]*Text=SIG\|') -and
  (-not $q134Sch.Contains("|RECORD=17|")) -and (-not $q134Sch.Contains("|RECORD=18|")) -and $q134Prj.Contains("PinSwapBy_Pin=0")
$q134Ok = $q134Saved -and ($uq134.ok -eq $true) -and ($uq134.steps_done -eq $uq134.steps_total)
Write-Host "Q-134 q134 $q134Ok $($uq134.steps_done) / $($uq134.steps_total) $q134Saved"
$sheetsOk = $sheetsOk -and $q134Ok; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $q134Ok'
# RUNBOOK §4g gap 4: vertex editing of a line / polygon by handles, saved
$sampleVe = Join-Path $Out "sample_vertexedit"
$uveF = Join-Path $Out "ui_script_vertexedit.json"
$uve = Read-Json $uveF
$veText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleVe "Child.SchDoc")))
$vertexeditOk = (Test-Rec $veText "|RECORD=6|" @("X1=400|", "X2=500|", "Y2=700|", "X3=600|")) -and
  (Test-Rec $veText "|RECORD=7|" @("X1=50|", "Y1=550|", "X2=300|", "X3=150|", "Y3=650|"))
$sheetsOk = $sheetsOk -and ($uve.ok -eq $true) -and ($uve.steps_done -eq $uve.steps_total) -and $vertexeditOk; Note-Sheets 'install_test.ps1:2293 $sheetsOk = $sheetsOk -and ($uve.ok -eq $true) -and ($uve.steps_done -eq $uve.steps_total) -and $vertexeditOk'
# RUNBOOK §4g gap 5: port name + designator edited in place (F2, type, Enter), saved
$sampleIp = Join-Path $Out "sample_inplace"
$uipF = Join-Path $Out "ui_script_inplace.json"
$uip = Read-Json $uipF
$ipText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleIp "Child.SchDoc")))
$inplaceOk = (Test-Rec $ipText "|RECORD=18|" @("Name=SIG_OUT|")) -and (Test-Rec $ipText "|RECORD=34|" @("Text=R7|"))
$sheetsOk = $sheetsOk -and ($uip.ok -eq $true) -and ($uip.steps_done -eq $uip.steps_total) -and $inplaceOk; Note-Sheets 'install_test.ps1:2300 $sheetsOk = $sheetsOk -and ($uip.ok -eq $true) -and ($uip.steps_done -eq $uip.steps_total) -and $inplaceOk'
# RUNBOOK §4g gap 6: designator Rotation / Justification / Font in Properties, Ctrl+S over Properties
$sampleTs = Join-Path $Out "sample_tsprops"
$utsF = Join-Path $Out "ui_script_tsprops.json"
$uts = Read-Json $utsF
$tsText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleTs "Child.SchDoc")))
$tspropsOk = Test-Rec $tsText "|RECORD=34|" @("Orientation=1|", "Justification=8|", "Text=R1|")
$sheetsOk = $sheetsOk -and ($uts.ok -eq $true) -and ($uts.steps_done -eq $uts.steps_total) -and $tspropsOk; Note-Sheets 'install_test.ps1:2307 $sheetsOk = $sheetsOk -and ($uts.ok -eq $true) -and ($uts.steps_done -eq $uts.steps_total) -and $tspropsOk'
# RUNBOOK §4g (data loss): closing a modified sheet asks Save / Don't Save / Cancel; Save writes it
$sampleCl = Join-Path $Out "sample_close"
$uclF = Join-Path $Out "ui_script_close.json"
$ucl = Read-Json $uclF
$clText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleCl "Child.SchDoc")))
$clRec = ($clText -split "\|RECORD=28\|")[1]
if ($clRec) { $clRec = ($clRec -split [char]0)[0] }
$closeOk = ($clRec -match "Location\.X=650") -and ($clRec -match "Corner\.X=850")
$sheetsOk = $sheetsOk -and ($ucl.ok -eq $true) -and ($ucl.steps_done -eq $ucl.steps_total) -and $closeOk; Note-Sheets 'install_test.ps1:2316 $sheetsOk = $sheetsOk -and ($ucl.ok -eq $true) -and ($ucl.steps_done -eq $ucl.steps_total) -and $closeOk'
# RUNBOOK §4g gap 14: middle-click on a document tab closes it; a modified one asks first and Save writes it
$sampleMt = Join-Path $Out "sample_middletab"
$umtF = Join-Path $Out "ui_script_middletab.json"
$umt = Read-Json $umtF
$mtText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleMt "Child.SchDoc")))
$mtRec = ($mtText -split "\|RECORD=28\|")[1]
if ($mtRec) { $mtRec = ($mtRec -split [char]0)[0] }
$middletabOk = ($mtRec -match "Location\.X=650") -and ($mtRec -match "Corner\.X=850")
$sheetsOk = $sheetsOk -and ($umt.ok -eq $true) -and ($umt.steps_done -eq $umt.steps_total) -and $middletabOk; Note-Sheets 'install_test.ps1:2325 $sheetsOk = $sheetsOk -and ($umt.ok -eq $true) -and ($umt.steps_done -eq $umt.steps_total) -and $middletabOk'
# brand slice 4b: Active Bar – face click, right-click group list, Bus picked (new face), placed + saved
$sampleAb = Join-Path $Out "sample_abar"
$uabF = Join-Path $Out "ui_script_activebar.json"
$uab = Read-Json $uabF
$tab = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleAb 'Top.SchDoc')))
$abBus = @([regex]::Matches($tab, '\|RECORD=26\|[^\x00]*') | ForEach-Object { $_.Value })
$abarOk = ($uab.ok -eq $true) -and ($uab.steps_done -eq $uab.steps_total) -and ($abBus.Count -eq 1) -and ($abBus[0] + '|').Contains('|X1=500|Y1=400|')
$brandOk = ($iconGroupBytes -ge 20) -and ($uth.ok -eq $true) -and ($uth.steps_done -eq $uth.steps_total) -and $abarOk
$sheetsOk = $sheetsOk -and $brandOk; Note-Sheets 'install_test.ps1:2334 $sheetsOk = $sheetsOk -and $brandOk'
# R2 drag fix (RefEDA compile R20261103T1909): branch wire placed onto R1's pin wire, R1 dragged past the T, saved
$sampleTd = Join-Path $Out "sample_tdrag"
$utdF = Join-Path $Out "ui_script_tdrag.json"
$utd = Read-Json $utdF
$tdt = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleTd 'Child.SchDoc')))
$tdragOk = $tdt.Contains('|X1=300|Y1=230|X2=250|Y2=230') -and $tdt.Contains('|X1=300|Y1=210|X2=300|Y2=230|X3=300|Y3=200|')
$sheetsOk = $sheetsOk -and ($utd.ok -eq $true) -and ($utd.steps_done -eq $utd.steps_total) -and $tdragOk; Note-Sheets 'install_test.ps1:2341 $sheetsOk = $sheetsOk -and ($utd.ok -eq $true) -and ($utd.steps_done -eq $utd.steps_total) -and $tdragOk'
# owner click-test #3: sheet entries and texts stay drawn when zooming in
$sampleZm = Join-Path $Out "sample_zoom"
$uzF = Join-Path $Out "ui_script_zoom.json"
$uz = Read-Json $uzF
$sheetsOk = $sheetsOk -and ($uz.ok -eq $true) -and ($uz.steps_done -eq $uz.steps_total); Note-Sheets 'install_test.ps1:2346 $sheetsOk = $sheetsOk -and ($uz.ok -eq $true) -and ($uz.steps_done -eq $uz.steps_total)'
# owner click-test #2 item 4: a sheet entry drags along its symbol (down, across to the left edge) and is saved
$sampleEn = Join-Path $Out "sample_entry"
$unF = Join-Path $Out "ui_script_entry.json"
$un = Read-Json $unF
$enText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleEn "Top.SchDoc")))
$enRec = [regex]::Match($enText, "\|RECORD=16[^\x00]*Name=LIN_TX[^\x00]*").Value
$entryOk = $enRec.Contains("|DistanceFromTop=7|") -and -not $enRec.Contains("|Side=")
$sheetsOk = $sheetsOk -and ($un.ok -eq $true) -and ($un.steps_done -eq $un.steps_total) -and $entryOk; Note-Sheets 'install_test.ps1:2354 $sheetsOk = $sheetsOk -and ($un.ok -eq $true) -and ($un.steps_done -eq $un.steps_total) -and $entryOk'
# owner click-test #2 item 4: a selected wire's end vertex drags on its own and is saved
$sampleWr = Join-Path $Out "sample_wire"
$uwF = Join-Path $Out "ui_script_wire.json"
$uw = Read-Json $uwF
$wrText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleWr "Top.SchDoc")))
$wrRec = [regex]::Match($wrText, "\|RECORD=27\|[^\x00]*").Value
$wireOk = $wrRec.Contains("|X1=300|Y1=450|X2=500|Y2=420|")
$sheetsOk = $sheetsOk -and ($uw.ok -eq $true) -and ($uw.steps_done -eq $uw.steps_total) -and $wireOk; Note-Sheets 'install_test.ps1:2362 $sheetsOk = $sheetsOk -and ($uw.ok -eq $true) -and ($uw.steps_done -eq $uw.steps_total) -and $wireOk'
# owner click-test #4 item 2 (library editor): pin Designator / Name / Pin Length typed in Properties, Ctrl+S
$samplePn = Join-Path $Out "sample_pin"
$upnF = Join-Path $Out "ui_script_pin.json"
$upn = Read-Json $upnF
$pnText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path $samplePn "Sample.SchLib")))
$pinOk = $pnText.Contains([string][char]3 + 'IN+' + [char]2 + 'A1') -and -not $pnText.Contains([string][char]1 + 'A' + [char]1 + '1')
$sheetsOk = $sheetsOk -and ($upn.ok -eq $true) -and ($upn.steps_done -eq $upn.steps_total) -and $pinOk; Note-Sheets 'install_test.ps1:2369 $sheetsOk = $sheetsOk -and ($upn.ok -eq $true) -and ($upn.steps_done -eq $upn.steps_total) -and $pinOk'
# audit F-E05: a junction, a note, a No-ERC marker and a directive drag (Undo / Redo) and are saved
$sampleKi = Join-Path $Out "sample_kinds"
$ukiF = Join-Path $Out "ui_script_kinds.json"
$uki = Read-Json $ukiF
$kiText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleKi "Child.SchDoc")))
$kiRecs = @([regex]::Matches($kiText, "\|RECORD=(?:29|28|22|43|41)\|[^\x00]*") | ForEach-Object { $_.Value + "|" })
function Test-KiRec([string]$rec, [string[]]$keys) { @($kiRecs | Where-Object { $r = $_; $r.StartsWith($rec) -and -not (@($keys | Where-Object { -not $r.Contains($_) }).Count) }).Count -gt 0 }
$kindsOk = (Test-KiRec "|RECORD=29|" @("|Location.X=300|", "|Location.Y=180|")) -and (Test-KiRec "|RECORD=28|" @("|Location.X=600|", "|Location.Y=350|", "|Corner.X=800|", "|Corner.Y=430|")) -and (Test-KiRec "|RECORD=22|" @("|Location.X=750|", "|Location.Y=250|")) -and (Test-KiRec "|RECORD=43|" @("|Location.X=650|", "|Location.Y=150|")) -and (Test-KiRec "|RECORD=41|" @("|Name=Rule|", "|Location.X=660|", "|Location.Y=170|"))
$sheetsOk = $sheetsOk -and ($uki.ok -eq $true) -and ($uki.steps_done -eq $uki.steps_total) -and $kindsOk; Note-Sheets 'install_test.ps1:2378 $sheetsOk = $sheetsOk -and ($uki.ok -eq $true) -and ($uki.steps_done -eq $uki.steps_total) -and $kindsOk'
# Q-375: a delete + File › Save, then a drag + Save keeps every other record (compared with an untouched sample)
$usd = Read-Json (Join-Path $Out "ui_script_savedel.json")
function Get-SdRecs([string]$folder) { $t = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out $folder) "Child.SchDoc"))); @([regex]::Matches($t, "\|RECORD=[^\x00]*") | ForEach-Object { $_.Value + "|" }) }
$sdRecs = Get-SdRecs "sample_savedel"; $sdRef = Get-SdRecs "sample_savedel_ref"
$sdWant = [System.Collections.ArrayList]@($sdRef | ForEach-Object { $_.Split('|')[1] }); $sdWant.Remove("RECORD=18")
$sdKindsOk = ((@($sdRecs | ForEach-Object { $_.Split('|')[1] }) | Sort-Object) -join ",") -eq ((@($sdWant) | Sort-Object) -join ",")
function Test-SdRec([string]$rec, [string[]]$keys) { @($sdRecs | Where-Object { $r = $_; $r.StartsWith($rec) -and -not (@($keys | Where-Object { -not $r.Contains($_) }).Count) }).Count -eq 1 }
$savedelOk = $sdKindsOk -and ($sdRecs.Count -eq ($sdRef.Count - 1)) -and (Test-SdRec "|RECORD=22|" @("|Location.X=750|", "|Location.Y=250|")) -and (Test-SdRec "|RECORD=29|" @("|Location.X=300|", "|Location.Y=200|")) -and (Test-SdRec "|RECORD=28|" @("|Text=Note|", "|Location.X=600|", "|Location.Y=300|")) -and (Test-SdRec "|RECORD=43|" @("|Name=Directive|")) -and (Test-SdRec "|RECORD=41|" @("|Name=Rule|", "|OwnerIndex=13|"))
$sheetsOk = $sheetsOk -and ($usd.ok -eq $true) -and ($usd.steps_done -eq $usd.steps_total) -and $savedelOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($usd.ok -eq $true) -and ($usd.steps_done -eq $usd.steps_total) -and $savedelOk'
# Q-548: File > Save on a board of an earlier version, opened and not edited: every patched text has its bytes again
$usrp = Read-Json (Join-Path $Out "ui_script_saverepair.json")
$srpHitsF = Join-Path $Out "patch_saverepair.txt"
$srpHits = ""
if (Test-Path $srpHitsF) { $srpHits = (Get-Content $srpHitsF -Raw).Trim() }
$srpText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_saverepair") "Demo.PcbDoc")))
$srpTexts = [regex]::Matches($srpText, '\x00\x00\x00\x80\x00\x00\x00\x80').Count
$saverepairOk = ($srpHits -eq "1 1 1 1") -and ($srpTexts -eq 4) -and ($usrp.ok -eq $true) -and ($usrp.steps_done -eq $usrp.steps_total)
Write-Host "Q-548 saverepair $saverepairOk $($usrp.steps_done) / $($usrp.steps_total) patch hits $srpHits texts $srpTexts"
$sheetsOk = $sheetsOk -and $saverepairOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and $saverepairOk'
# Q-235: the preset -5 points down, the smallest sheet symbol keeps its first corner, Space turned the sample's symbol
$upsh = Read-Json (Join-Path $Out "ui_script_portsheet.json")
$ptText = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_portsheet") "Top.SchDoc")))
$ptRecs = @([regex]::Matches($ptText, "\|RECORD=[^\x00]*") | ForEach-Object { $_.Value + "|" })
function Test-PtRec([string]$rec, [string[]]$keys) { @($ptRecs | Where-Object { $r = $_; $r.StartsWith($rec) -and -not (@($keys | Where-Object { -not $r.Contains($_) }).Count) }).Count -eq 1 }
$portsheetOk = (Test-PtRec "|RECORD=17|" @("|Text=-5|", "|Style=2|", "|Orientation=3|")) -and (Test-PtRec "|RECORD=15|" @("|Location.X=600|", "|Location.Y=350|", "|XSize=10|", "|YSize=10|")) -and (Test-PtRec "|RECORD=15|" @("|XSize=100|", "|YSize=200|")) -and (Test-PtRec "|RECORD=16|" @("|Name=IN_POS|", "|Side=3|", "|DistanceFromTop=8|")) -and (Test-PtRec "|RECORD=16|" @("|Name=LIN_TX|", "|Side=2|", "|DistanceFromTop=2|"))
$sheetsOk = $sheetsOk -and ($upsh.ok -eq $true) -and ($upsh.steps_done -eq $upsh.steps_total) -and $portsheetOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($upsh.ok -eq $true) -and ($upsh.steps_done -eq $upsh.steps_total) -and $portsheetOk'
# Q-362: after File › Save As the board carries its new name at once - the ODB++ job is board2.tgz, not demo.tgz
$usn = Read-Json (Join-Path $Out "ui_script_saveasname.json")
$snDir = Join-Path (Join-Path (Join-Path $Out "sample_saveasname") "Project Outputs for Demo") "ODB"
$saveasnameOk = (Test-Path (Join-Path $snDir "board2.tgz")) -and -not (Test-Path (Join-Path $snDir "demo.tgz"))
$sheetsOk = $sheetsOk -and ($usn.ok -eq $true) -and ($usn.steps_done -eq $usn.steps_total) -and $saveasnameOk; Note-Sheets 'install_test.ps1 $sheetsOk = $sheetsOk -and ($usn.ok -eq $true) -and ($usn.steps_done -eq $usn.steps_total) -and $saveasnameOk'
# R4 Project › Release…: Releases/Demo_A/ (sources, outputs, checks, manifest.json) + Releases/Demo_A.zip
$sampleRl = Join-Path $Out "sample_release"
$urlF = Join-Path $Out "ui_script_release.json"
$url = Read-Json $urlF
$relMan = Join-Path $sampleRl "Releases\Demo_A\manifest.json"
$relText = if (Test-Path $relMan) { Get-Content -Raw $relMan } else { "" }
$releaseOk = (Test-Path (Join-Path $sampleRl "Releases\Demo_A.zip")) -and $relText.Contains("sources/Demo.PrjPcb") -and $relText.Contains("outputs/Gerber/") -and $relText.Contains("outputs/IPC-2581/") -and $relText.Contains("checks/validate.txt")
$sheetsOk = $sheetsOk -and ($url.ok -eq $true) -and ($url.steps_done -eq $url.steps_total) -and $releaseOk; Note-Sheets 'install_test.ps1:2386 $sheetsOk = $sheetsOk -and ($url.ok -eq $true) -and ($url.steps_done -eq $url.steps_total) -and $releaseOk'
# R4 OutJob output settings: Demo.OutJob tab › Settings column, Generate Content → outputs named by the OutJob
$sampleOj = Join-Path $Out "sample_outjob"
$uojF = Join-Path $Out "ui_script_outjob.json"
$uoj = Read-Json $uojF
$ojDir = Join-Path $sampleOj "Project Outputs for Demo\OUTING_Demo_Rev_B"
$ojPnp = Join-Path $ojDir "Demo_Pick Place\Demo_Generates pick and place files.csv"
$ojTxt = $ojPnp -replace '\.csv$', '.txt'
$ojText = if (Test-Path -LiteralPath $ojTxt) { (Get-Content -Raw -LiteralPath $ojTxt) -split "`r`n" } else { @("") }
$ojLines = if (Test-Path -LiteralPath $ojPnp) { (Get-Content -Raw -LiteralPath $ojPnp) -split "`r`n" } else { @("") * 14 }
$outjobOk = ($ojLines[10] -eq "Units used: mm") -and ($ojLines[12] -eq '"Designator","Comment","Footprint","Center-X(mm)","Center-Y(mm)","Layer","Rotation"') -and (@($ojLines | Where-Object { $_.StartsWith('"R1",') }).Count -gt 0) -and (@($ojText | Where-Object { $_.StartsWith('R1 ') }).Count -gt 0) -and (Test-Path -LiteralPath (Join-Path $ojDir "Demo_BOM\Demo_Bill of Materials.xlsx")) -and (Test-Path -LiteralPath (Join-Path $ojDir "Demo_GerberX2\Demo_Gerber X2 Files_Copper_Signal_Top.gbr"))
$sheetsOk = $sheetsOk -and ($uoj.ok -eq $true) -and ($uoj.steps_done -eq $uoj.steps_total) -and $outjobOk; Note-Sheets 'install_test.ps1:2395 $sheetsOk = $sheetsOk -and ($uoj.ok -eq $true) -and ($uoj.steps_done -eq $uoj.steps_total) -and $outjobOk'
# R3 Repour Selected: click selects the GND pour, Tools › Polygon Pours › Repour Selected, saved
$sampleRs = Join-Path $Out "sample_repsel"
$ursF = Join-Path $Out "ui_script_repour_sel.json"
$urs = Read-Json $ursF
$repselOk = (Get-FileHash (Join-Path $sampleRs 'Demo.PcbDoc')).Hash -ne (Get-FileHash (Join-Path (Join-Path $Out "sample_fresh") 'Demo.PcbDoc')).Hash
$sheetsOk = $sheetsOk -and ($urs.ok -eq $true) -and ($urs.steps_done -eq $urs.steps_total) -and $repselOk; Note-Sheets 'install_test.ps1:2401 $sheetsOk = $sheetsOk -and ($urs.ok -eq $true) -and ($urs.steps_done -eq $urs.steps_total) -and $repselOk'
# R3 arc: Place › Arc (Center) on the sample board (no arc before), saved into a new Arcs6 storage
$sampleAr = Join-Path $Out "sample_arc"
$uarF = Join-Path $Out "ui_script_arc.json"
$uar = Read-Json $uarF
$arText = [System.Text.Encoding]::Unicode.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleAr "Demo.PcbDoc")))
$arText0 = [System.Text.Encoding]::Unicode.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fresh") "Demo.PcbDoc")))
$arcOk = $arText.Contains("Arcs6") -and -not $arText0.Contains("Arcs6")
$sheetsOk = $sheetsOk -and ($uar.ok -eq $true) -and ($uar.steps_done -eq $uar.steps_total) -and $arcOk; Note-Sheets 'install_test.ps1:2409 $sheetsOk = $sheetsOk -and ($uar.ok -eq $true) -and ($uar.steps_done -eq $uar.steps_total) -and $arcOk'
# R3 flip: L while dragging a part flips it to the bottom, saved (Components6 LAYER=BOTTOM)
$sampleFl = Join-Path $Out "sample_flip"
$uflF = Join-Path $Out "ui_script_flip.json"
$ufl = Read-Json $uflF
$flText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleFl "Demo.PcbDoc")))
$flText0 = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_fresh") "Demo.PcbDoc")))
$flipOk = ([regex]::Matches($flText, "\|LAYER=BOTTOM\|").Count) -eq ([regex]::Matches($flText0, "\|LAYER=BOTTOM\|").Count + 1)
$sheetsOk = $sheetsOk -and ($ufl.ok -eq $true) -and ($ufl.steps_done -eq $ufl.steps_total) -and $flipOk; Note-Sheets 'install_test.ps1:2417 $sheetsOk = $sheetsOk -and ($ufl.ok -eq $true) -and ($ufl.steps_done -eq $ufl.steps_total) -and $flipOk'
# Edit > Move > Flip Selection: the locked R1 is on the bottom and still locked
$ufs = Read-Json (Join-Path $Out "ui_script_flipsel.json")
$fsText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path (Join-Path $Out "sample_flipsel") "Demo.PcbDoc")))
$flipselSaved = @()
foreach ($k in @("\|LAYER=BOTTOM\|", "\|LOCKED=TRUE")) { $flipselSaved += [regex]::Matches($fsText, $k).Count - [regex]::Matches($flText0, $k).Count }
$flipselOk = ($ufs.ok -eq $true) -and ($ufs.steps_done -eq $ufs.steps_total) -and (($flipselSaved -join ",") -eq "1,1")
Write-Host "flipsel $($ufs.ok) $($ufs.steps_done)/$($ufs.steps_total) saved $flipselSaved"
$sheetsOk = $sheetsOk -and $flipselOk; Note-Sheets 'flipsel: the ui-script or the saved side and lock of R1'
# R2 bus: Place › Bus + P, U bus entry, saved as records 26 / 37
$sampleBs = Join-Path $Out "sample_bus"
$ubsF = Join-Path $Out "ui_script_bus.json"
$ubs = Read-Json $ubsF
$bsText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes((Join-Path $sampleBs "Top.SchDoc")))
$bsRec = [regex]::Match($bsText, "\|RECORD=26\|[^\x00]*").Value + "|"
$beRec = [regex]::Match($bsText, "\|RECORD=37\|[^\x00]*").Value + "|"
$busOk = $bsRec.Contains("|X1=500|Y1=400|X2=700|Y2=400|X3=700|Y3=500|") -and $beRec.Contains("|Location.X=550|") -and $beRec.Contains("|Location.Y=400|") -and $beRec.Contains("|Corner.X=560|") -and $beRec.Contains("|Corner.Y=410|")
$sheetsOk = $sheetsOk -and ($ubs.ok -eq $true) -and ($ubs.steps_done -eq $ubs.steps_total) -and $busOk; Note-Sheets 'install_test.ps1:2426 $sheetsOk = $sheetsOk -and ($ubs.ok -eq $true) -and ($ubs.steps_done -eq $ubs.steps_total) -and $busOk'
# R2: the installed binary moves a sheet symbol like a mouse drag (one undo step "Move") and saves the sheet
$sheetsOk = $sheetsOk -and ($sp.edit.ok -eq $true) -and ($sp.edit.undo_label -eq "Move"); Note-Sheets 'install_test.ps1:2428 $sheetsOk = $sheetsOk -and ($sp.edit.ok -eq $true) -and ($sp.edit.undo_label -eq "Move")'
$sheetsOk = $sheetsOk -and ("$($sp.edit.validate)".StartsWith("Validate Demo: 2 sheets")); Note-Sheets 'install_test.ps1:2429 $sheetsOk = $sheetsOk -and ("$($sp.edit.validate)".StartsWith("Validate Demo: 2 sheets"))'
$sheetsOk = $sheetsOk -and ("$($sp.edit.drc)".StartsWith("Design Rule Check Demo.PcbDoc:")); Note-Sheets 'install_test.ps1:2430 $sheetsOk = $sheetsOk -and ("$($sp.edit.drc)".StartsWith("Design Rule Check Demo.PcbDoc:"))'
# R4: Design > Netlist For Project > Protel
$sheetsOk = $sheetsOk -and ($sp.edit.netlist.ok -eq $true); Note-Sheets 'install_test.ps1:2432 $sheetsOk = $sheetsOk -and ($sp.edit.netlist.ok -eq $true)'
# R4: File > Smart PDF (2 sheets + board pages)
$sheetsOk = $sheetsOk -and ($sp.edit.smart_pdf.ok -eq $true) -and ($sp.edit.smart_pdf.pages -ge 4); Note-Sheets 'install_test.ps1:2434 $sheetsOk = $sheetsOk -and ($sp.edit.smart_pdf.ok -eq $true) -and ($sp.edit.smart_pdf.pages -ge 4)'
# R5: the sample schematic library opens (1 component, 2 pins)
$sheetsOk = $sheetsOk -and ($sp.edit.library.components -eq 1) -and ($sp.edit.library.pins -eq 2); Note-Sheets 'install_test.ps1:2436 $sheetsOk = $sheetsOk -and ($sp.edit.library.components -eq 1) -and ($sp.edit.library.pins -eq 2)'
# R5: the sample footprint library opens (1 footprint, 2 pads)
$sheetsOk = $sheetsOk -and ($sp.edit.library.footprints -eq 1) -and ($sp.edit.library.footprint_pads -eq 2); Note-Sheets 'install_test.ps1:2438 $sheetsOk = $sheetsOk -and ($sp.edit.library.footprints -eq 1) -and ($sp.edit.library.footprint_pads -eq 2)'
# R4: OutJob > Generate Content (4 supported outputs of the sample OutJob)
$sheetsOk = $sheetsOk -and ($sp.edit.outjob.files -ge 15) -and ("$($sp.edit.outjob.line)".Contains(" 5 outputs generated")); Note-Sheets 'install_test.ps1:2440 $sheetsOk = $sheetsOk -and ($sp.edit.outjob.files -ge 15) -and ("$($sp.edit.outjob.line)".Contains(" 5 outputs'
# R2: X mirror + Save in the installed binary
$sheetsOk = $sheetsOk -and ($sp.edit.mirror.ok -eq $true); Note-Sheets 'install_test.ps1:2442 $sheetsOk = $sheetsOk -and ($sp.edit.mirror.ok -eq $true)'
# R3: board move (drag) + File > Save through the PcbDoc writer in the installed binary
$sheetsOk = $sheetsOk -and ($sp.edit.board_move.ok -eq $true) -and ($sp.edit.board_move.undo_label -eq "Move"); Note-Sheets 'install_test.ps1:2444 $sheetsOk = $sheetsOk -and ($sp.edit.board_move.ok -eq $true) -and ($sp.edit.board_move.undo_label -eq "Move")'
# R3: Interactive Routing core (tr-route) + Save in the installed binary
$sheetsOk = $sheetsOk -and ($sp.edit.route.ok -eq $true); Note-Sheets 'install_test.ps1:2446 $sheetsOk = $sheetsOk -and ($sp.edit.route.ok -eq $true)'
# R3 writer v1: Place > Track / Via + Delete + Save in the installed binary (2 tracks + 1 via in the re-read file)
$sheetsOk = $sheetsOk -and ($sp.edit.board_place.ok -eq $true) -and ($sp.edit.board_place.tracks_added -eq 2) -and ($sp.edit.board_place.vias_added -eq 1); Note-Sheets 'install_test.ps1:2448 $sheetsOk = $sheetsOk -and ($sp.edit.board_place.ok -eq $true) -and ($sp.edit.board_place.tracks_added -eq 2) '
# R3 polygon pour: Tools > Polygon Pours > Repour All + Save (PcbDoc writer v2)
$sheetsOk = $sheetsOk -and ($sp.edit.repour.ok -eq $true) -and ($sp.edit.repour.regions_in_file -ge 1); Note-Sheets 'install_test.ps1:2450 $sheetsOk = $sheetsOk -and ($sp.edit.repour.ok -eq $true) -and ($sp.edit.repour.regions_in_file -ge 1)'
# R5: library component edit + Save (SchLib writer v0)
$sheetsOk = $sheetsOk -and ($sp.edit.lib_edit.ok -eq $true); Note-Sheets 'install_test.ps1:2452 $sheetsOk = $sheetsOk -and ($sp.edit.lib_edit.ok -eq $true)'
$sheetsOk = $sheetsOk -and ($sp.edit.lib_add_delete.ok -eq $true); Note-Sheets 'install_test.ps1:2453 $sheetsOk = $sheetsOk -and ($sp.edit.lib_add_delete.ok -eq $true)'
$sheetsOk = $sheetsOk -and ($sp.edit.footprint_edit.ok -eq $true); Note-Sheets 'install_test.ps1:2454 $sheetsOk = $sheetsOk -and ($sp.edit.footprint_edit.ok -eq $true)'
$sheetsOk = $sheetsOk -and ($sp.edit.footprint_add_delete.ok -eq $true); Note-Sheets 'install_test.ps1:2455 $sheetsOk = $sheetsOk -and ($sp.edit.footprint_add_delete.ok -eq $true)'
# R3: Design > Layer Stack Manager / Rules open on the board
$sheetsOk = $sheetsOk -and ($sp.edit.design.stack_entries -ge 3); Note-Sheets 'install_test.ps1:2457 $sheetsOk = $sheetsOk -and ($sp.edit.design.stack_entries -ge 3)'
# R4 slices 1–2: every output menu writes files in the installed binary
$outs = $sp.edit.outputs
$sheetsOk = $sheetsOk -and (@($outs.PSObject.Properties).Count -eq 10) -and (@($outs.PSObject.Properties | Where-Object { $_.Value -le 0 }).Count -eq 0) -and ($outs."Gerber Files + NC Drill" -ge 10); Note-Sheets 'install_test.ps1:2460 $sheetsOk = $sheetsOk -and (@($outs.PSObject.Properties).Count -eq 10) -and (@($outs.PSObject.Properties | Whe'
# R4: Bill of Materials - All Variants (no variations + 2 variants, each BOM different: not fitted / alternate part)
$sheetsOk = $sheetsOk -and ($sp.edit.bom_variants.csv -eq 3) -and ($sp.edit.bom_variants.distinct -eq 3); Note-Sheets 'install_test.ps1:2462 $sheetsOk = $sheetsOk -and ($sp.edit.bom_variants.csv -eq 3) -and ($sp.edit.bom_variants.distinct -eq 3)'
# R1 layers: the board tab shows its layer tabs (Top Layer + Multi-Layer on the sample board), Top Layer active
$board = @($sp.sheets | Where-Object { $_.doc -like "*.PcbDoc" })
$sheetsOk = $sheetsOk -and ($board.Count -eq 1) -and (@($board[0].layer_tabs) -contains "Top Layer") -and (@($board[0].layer_tabs) -contains "Multi-Layer") -and (@($board[0].layer_tabs) -contains "Top Overlay") -and ($board[0].active_layer -eq "Top Layer"); Note-Sheets 'install_test.ps1:2465 $sheetsOk = $sheetsOk -and ($board.Count -eq 1) -and (@($board[0].layer_tabs) -contains "Top Layer") -and (@($'
$menus = "File,Edit,View,Project,Place,Design,Tools,Reports,Window,Help"
$ok = $sheetsOk -and $s.ok -and (($s.menus -join ",") -eq $menus) -and (@("Projects","Properties","Messages","Start") | Where-Object { $s.panels -notcontains $_ }).Count -eq 0
Invoke-Uninstall
$left = Test-Path $exe.FullName
$owLeft = Get-OpenWith
$installerOpts = [ordered]@{ previous_name_upgrade = $oldUpgrade; open_with_after_install = $owInstalled; default_program_changed = $owDefault; example_project = $exampleOk; example_path = $examplePrj; open_with_after_uninstall = $owLeft }
$installerOptsOk = ($owInstalled.Count -eq $owExts.Count) -and ($owDefault.Count -eq 0) -and $exampleOk -and ($owLeft.Count -eq 0)
$res = [ordered]@{ ok = ($ok -and -not $left -and $installerOptsOk); installer_options = $installerOpts; installer_options_ok = $installerOptsOk; installer_bytes = $size; launch_to_exit_ms = $sw.ElapsedMilliseconds;
  installed_binary = $exe.FullName; brand = [ordered]@{ exe_icon_group_bytes = $iconGroupBytes; ui_script_theme = "$($uth.steps_done)/$($uth.steps_total)"; ui_script_activebar = "$($uab.steps_done)/$($uab.steps_total)"; ok = $brandOk }; uninstalled = (-not $left); ui_script_tune = [ordered]@{ ok = $ut.ok; steps = "$($ut.steps_done)/$($ut.steps_total)"; paths = @($ut.steps | ForEach-Object { $_.path }) }; ui_script_start = [ordered]@{ ok = $us.ok; steps = "$($us.steps_done)/$($us.steps_total)" }; ui_script_repour_sel = [ordered]@{ ok = $urs.ok; steps = "$($urs.steps_done)/$($urs.steps_total)"; board_saved = $repselOk }; ui_script_arc = [ordered]@{ ok = $uar.ok; steps = "$($uar.steps_done)/$($uar.steps_total)"; arcs6_storage_written = $arcOk }; ui_script_flip = [ordered]@{ ok = $ufl.ok; steps = "$($ufl.steps_done)/$($ufl.steps_total)"; saved_ok = $flipOk }; ui_script_bus = [ordered]@{ ok = $ubs.ok; steps = "$($ubs.steps_done)/$($ubs.steps_total)"; saved_records = @($bsRec, $beRec); saved_ok = $busOk }; ui_script_pin = [ordered]@{ ok = $upn.ok; steps = "$($upn.steps_done)/$($upn.steps_total)"; saved_ok = $pinOk }; ui_script_kinds = [ordered]@{ ok = $uki.ok; steps = "$($uki.steps_done)/$($uki.steps_total)"; saved_records = $kiRecs; saved_ok = $kindsOk }; ui_script_wire = [ordered]@{ ok = $uw.ok; steps = "$($uw.steps_done)/$($uw.steps_total)"; saved_record = $wrRec; saved_ok = $wireOk }; ui_script_nudge = [ordered]@{ ok = $unu.ok; steps = "$($unu.steps_done)/$($unu.steps_total)"; saved_ok = $nudgeOk }; ui_script_entry = [ordered]@{ ok = $un.ok; steps = "$($un.steps_done)/$($un.steps_total)"; saved_record = $enRec; saved_ok = $entryOk }; ui_script_zoom = [ordered]@{ ok = $uz.ok; steps = "$($uz.steps_done)/$($uz.steps_total)"; details = @($uz.steps | Where-Object { $_.path -like "*drawn*" } | ForEach-Object { $_.detail }) }; ui_script_layout = [ordered]@{ ok = $uy.ok; steps = "$($uy.steps_done)/$($uy.steps_total)"; paths = @($uy.steps | ForEach-Object { $_.path }) }; ui_script_pair = [ordered]@{ ok = $up.ok; steps = "$($up.steps_done)/$($up.steps_total)"; paths = @($up.steps | ForEach-Object { $_.path }) }; ui_script_library = [ordered]@{ ok = $ul.ok; steps = "$($ul.steps_done)/$($ul.steps_total)"; libraries_changed = $libsChanged; paths = @($ul.steps | ForEach-Object { $_.path }) }; ui_script_board = [ordered]@{ ok = $ub.ok; steps = "$($ub.steps_done)/$($ub.steps_total)"; paths = @($ub.steps | ForEach-Object { $_.path }) }; ui_script_edit = [ordered]@{ ok = $ue.ok; steps = "$($ue.steps_done)/$($ue.steps_total)"; sheet_saved = $saved; paths = @($ue.steps | ForEach-Object { $_.path }) }; ui_script = [ordered]@{ ok = $ui.ok; steps = "$($ui.steps_done)/$($ui.steps_total)"; paths = @($ui.steps | ForEach-Object { $_.path }) }; open_usability = [ordered]@{ quoted = $oq.ok; folder = $of.ok; missing_error = $om.open_error }; smoke = $s; project_smoke = $sp }
$res.route_budget = $rb
$res.sheets_first_false = $script:sheetsWhy
$res.ui_script_q42 = $q42Rep
if ($mergeRun) { $res.shards = @($merge.shards) }
# Q-360: the owner's install is put back now (the finally block below repeats it only after a failure) and compared
Restore-OwnerInstall
$ownerAfter = Get-OwnerInstallState
$ownerChanged = @($ownerBefore.Keys | Where-Object { $ownerBefore[$_] -ne $ownerAfter[$_] })
$res.owner_install_kept = [ordered]@{ ok = ($ownerChanged.Count -eq 0); items = $ownerBefore.Count; present_before = @($ownerBefore.Keys | Where-Object { $ownerBefore[$_] -ne "<none>" }); changed = $ownerChanged }
if ($ownerChanged.Count -gt 0) { $res.ok = $false; Write-Host "::error title=owner install changed::the test changed the owner's installation: $($ownerChanged -join ', ')" }
$res | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $Out "install_test.json")
Get-Content (Join-Path $Out "install_test.json")
if (-not $res.ok) { exit 1 }
} finally { Restore-OwnerInstall }
