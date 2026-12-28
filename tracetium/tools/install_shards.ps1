# Q-333: the Windows installed-app test in shards. desktop.yml runs install_test.ps1 -Shard k -Shards 2 on the two
# self-hosted Windows machines (each shard serial, in one process - Q-139), then install_test.ps1 -MergeShards <dir> once:
# it copies the shards' outputs into one out dir, proves every step ran exactly once, and runs the checks and the summary
# of the serial test on them. Dot-sourced by install_test.ps1; no step and no check lives here.
# A shard takes WHOLE groups of tools/install_step_groups.py (steps that share a declared resource under the out dir
# stay together, in install_steps.json order). Get-InstallStepGroups is a port of its groups() and Get-InstallStepShards
# of its shards(); tools/test_install_shards.py proves both give the same answer as the Python file.

# files and folders the hook_<script> functions of install_test.sh write under the out dir (HOOK_RESOURCES there)
$script:shardHookResources = @{
  "nodialog" = @("fakebin", "nobus", "zenity_called.txt")
  "openfolder" = @("fakebin_of", "openfolder_helper_called.txt", "openfolder_bus.txt", "openfolder_bus.log")
}

function Get-ShardTop([string]$path) { return ($path -replace '\\', '/').Split('/')[0] }

function Get-EmptyDirs([string]$root) {
  # folders without any entry, relative to $root: an artifact holds files only, and a check may ask for an empty folder
  foreach ($d in @(Get-ChildItem -LiteralPath $root -Recurse -Directory -Force)) {
    if (@(Get-ChildItem -LiteralPath $d.FullName -Force).Count -eq 0) { $d.FullName.Substring($root.Length).TrimStart('\', '/') }
  }
}

function Get-FileTimes([string]$root) {
  # "<ticks>|<path below $root>" of every file: an artifact does not keep the time a file was written, and a check may
  # compare two of them (pdn: the board was not written again)
  foreach ($f in @(Get-ChildItem -LiteralPath $root -Recurse -File -Force)) {
    "$($f.LastWriteTimeUtc.Ticks)|" + ($f.FullName.Substring($root.Length).TrimStart('\', '/') -replace '/', '\')
  }
}

function Get-InstallStepResources($step) {
  $r = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::Ordinal)
  foreach ($d in @($step.fresh)) { if ($d) { [void]$r.Add([string]$d) } }
  foreach ($f in @($step.fixtures)) { if ($f) { [void]$r.Add((Get-ShardTop $f.path)) } }
  if ($step.copy_after) { [void]$r.Add((Get-ShardTop $step.copy_after[1])); [void]$r.Add((Get-ShardTop $step.copy_after[0])) }
  foreach ($k in @("project", "config_dir", "legacy_config_dir", "documents_dir")) { if ($step.$k) { [void]$r.Add([string]$step.$k) } }
  foreach ($p in @($step.patch)) { if ($p) { [void]$r.Add((Get-ShardTop $p.path)) } }
  foreach ($u in @($step.uses)) { if ($u) { [void]$r.Add([string]$u) } }
  [void]$r.Add([string]$step.report)
  [void]$r.Add("run_" + ([string]$step.report -replace '\.[^./\\]*$', '') + ".log")
  if ($script:shardHookResources.ContainsKey([string]$step.script)) { foreach ($h in $script:shardHookResources[[string]$step.script]) { [void]$r.Add($h) } }
  return ,$r
}

function Get-InstallStepGroups($steps) {
  # group id of every step = index of the first step of its connected component (steps sharing a resource)
  $steps = @($steps)
  $parent = New-Object 'int[]' $steps.Count
  for ($i = 0; $i -lt $steps.Count; $i++) { $parent[$i] = $i }
  $owner = New-Object 'System.Collections.Generic.Dictionary[string,int]' ([StringComparer]::Ordinal)
  for ($i = 0; $i -lt $steps.Count; $i++) {
    foreach ($res in (Get-InstallStepResources $steps[$i])) {
      if ($owner.ContainsKey($res)) {
        $a = $owner[$res]; while ($parent[$a] -ne $a) { $a = $parent[$a] }
        $b = $i; while ($parent[$b] -ne $b) { $b = $parent[$b] }
        if ($a -lt $b) { $parent[$b] = $a } elseif ($b -lt $a) { $parent[$a] = $b }
      } else { $owner[$res] = $i }
    }
  }
  $ids = New-Object 'int[]' $steps.Count
  for ($i = 0; $i -lt $steps.Count; $i++) { $x = $i; while ($parent[$x] -ne $x) { $x = $parent[$x] }; $ids[$i] = $x }
  return ,$ids
}

function Get-InstallStepShards($steps, [int]$shards) {
  # shard of every step (-1 = a "linux" step, never run here): groups by their number of Windows steps, largest
  # first (ties: lower group id first), each to the shard with the fewest steps so far (ties: lower shard)
  $steps = @($steps)
  $ids = Get-InstallStepGroups $steps
  $size = @{}
  for ($i = 0; $i -lt $steps.Count; $i++) { if ($steps[$i].platform -ne 'linux') { $size[$ids[$i]] = 1 + $(if ($size.ContainsKey($ids[$i])) { $size[$ids[$i]] } else { 0 }) } }
  $order = @($size.Keys | Sort-Object @{ Expression = { $size[$_] }; Descending = $true }, @{ Expression = { $_ }; Ascending = $true })
  $load = New-Object 'int[]' $shards
  $shardOfGroup = @{}
  foreach ($g in $order) {
    $best = 0
    for ($k = 1; $k -lt $shards; $k++) { if ($load[$k] -lt $load[$best]) { $best = $k } }
    $shardOfGroup[$g] = $best; $load[$best] += $size[$g]
  }
  $res = New-Object 'int[]' $steps.Count
  for ($i = 0; $i -lt $steps.Count; $i++) { $res[$i] = $(if ($steps[$i].platform -eq 'linux') { -1 } else { $shardOfGroup[$ids[$i]] }) }
  return ,$res
}

function Get-ShardIdentity([string]$installer) {
  # what a shard and its merge must share: the CI run, its commit and the very installer file
  return [ordered]@{ run = "$env:GITHUB_RUN_ID"; commit = "$env:GITHUB_SHA"; installer = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash }
}

function Merge-InstallShards([string]$from, [string]$out, $steps, $identity) {
  # copies every shard folder under $from (a folder holding shard_<k>.json, as install_test.ps1 -Shard writes it) into
  # $out and returns @{ problems = <sentences>; focus = <focus steals of all shards>; shards = <summary>; outs = <the
  # folders the shards wrote to on their machines> }. Folders a shard left empty are made again, and every file gets the
  # time it was written on the shard's machine.
  # A problem: a shard missing, twice, unfinished, failed or not of $identity (Get-ShardIdentity: the output of an older
  # run left in a kept workspace); a step not run, run twice or in the wrong shard (a group
  # split across shards); one file written by two shards. Shard-local files are kept apart: steps.log is appended
  # (shard 0 first), logs\ goes to logs\shard<k>\, the installer's stand-in files of the previous name are dropped
  # (the merge run's own install writes them again).
  $problems = New-Object System.Collections.Generic.List[string]
  $focus = @(); $summary = @(); $outs = @()
  $steps = @($steps)
  $dirs = @(Get-ChildItem -Path $from -Recurse -Filter "shard_*.json" -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Directory.FullName } | Sort-Object -Unique)
  $mans = @{}
  foreach ($d in $dirs) {
    foreach ($mf in @(Get-ChildItem -Path $d -Filter "shard_*.json" -File)) {
      try { $m = Get-Content -Raw $mf.FullName | ConvertFrom-Json } catch { $problems.Add("$($mf.FullName): unreadable shard report"); continue }
      if ($mans.ContainsKey([int]$m.shard)) { $problems.Add("shard $($m.shard) found twice ($($mans[[int]$m.shard].dir), $d)"); continue }
      $mans[[int]$m.shard] = @{ m = $m; dir = $d }
    }
  }
  $n = 0
  foreach ($v in $mans.Values) { if ([int]$v.m.shards -gt $n) { $n = [int]$v.m.shards } }
  if ($n -lt 1) { $problems.Add("no shard report (shard_<k>.json) under $from"); return @{ problems = @($problems); focus = @(); shards = @(); outs = @() } }
  foreach ($v in $mans.Values) { if ([int]$v.m.shards -ne $n) { $problems.Add("shard $($v.m.shard) was run with -Shards $($v.m.shards), another with -Shards $n") } }
  for ($k = 0; $k -lt $n; $k++) {
    if (-not $mans.ContainsKey($k)) { $problems.Add("shard $k of $n is missing (its job did not upload install-test-Windows-shard-$k)"); continue }
    $m = $mans[$k].m
    foreach ($id in @($identity.get_Keys())) { if ([string]$m.$id -ne [string]$identity[$id]) { $problems.Add("shard $k is not of this run: $id '$($m.$id)', expected '$($identity[$id])'") } }
    if ($m.complete -ne $true) { $problems.Add("shard $k did not finish its steps (last step: $($m.last_step)) - see its job log and steps.log") }
    foreach ($x in @($m.missing)) { if ($x) { $problems.Add("shard ${k}: ui-script $x wrote no report") } }
    if ($m.uninstalled -ne $true) { $problems.Add("shard ${k}: the silent uninstall left the installed exe") }
    $focus += @($m.focus_steals | Where-Object { $_ })
    if ($m.out) { $outs += [string]$m.out }
    $summary += [ordered]@{ shard = $k; machine = $m.machine; steps = @($m.steps).Count; seconds = $m.seconds; complete = $m.complete }
  }
  # every Windows step exactly once, and in the shard the current grouping gives it (whole groups only)
  $want = Get-InstallStepShards $steps $n
  $ranIn = @{}
  foreach ($k in $mans.Keys) { foreach ($s in @($mans[$k].m.steps)) { if ($s) { if (-not $ranIn.ContainsKey($s)) { $ranIn[$s] = @() }; $ranIn[$s] += $k } } }
  for ($i = 0; $i -lt $steps.Count; $i++) {
    $name = [string]$steps[$i].script
    if ($want[$i] -lt 0) { if ($ranIn.ContainsKey($name)) { $problems.Add("Linux-only step $name ran in shard $($ranIn[$name] -join ',')") }; continue }
    $got = @(); if ($ranIn.ContainsKey($name)) { $got = @($ranIn[$name]) }
    if ($got.Count -eq 0) {
      # a shard that stopped early already has its own problem line; name the steps it never reached only once
      if (-not ($mans.ContainsKey($want[$i]) -and $mans[$want[$i]].m.complete -ne $true)) { $problems.Add("step $name ran in no shard") }
    } elseif ($got.Count -gt 1) { $problems.Add("step $name ran $($got.Count) times (shards $($got -join ','))") }
    elseif ($got[0] -ne $want[$i]) { $problems.Add("step $name ran in shard $($got[0]), its group belongs to shard $($want[$i])") }
  }
  # get_Keys(): a hashtable key named like a property ("keys" is a step) would hide .Keys
  $known = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::Ordinal)
  foreach ($st in $steps) { [void]$known.Add([string]$st.script) }
  foreach ($s in $ranIn.get_Keys()) { if (-not $known.Contains([string]$s)) { $problems.Add("shard ran step $s, which install_steps.json does not have") } }
  # copy: one file written by two shards is a collision (named), never overwritten
  New-Item -ItemType Directory -Force -Path $out | Out-Null
  $seen = @{}
  $stepsLog = New-Object System.Collections.Generic.List[string]
  foreach ($k in (@($mans.Keys) | Sort-Object)) {
    $d = $mans[$k].dir
    $times = @{}
    foreach ($t in @($mans[$k].m.file_times)) { if ($t) { $at, $name = ([string]$t).Split([char[]]'|', 2); $times[$name] = [long]$at } }
    foreach ($f in @(Get-ChildItem -Path $d -Recurse -File -Force)) {
      $rel = $f.FullName.Substring($d.Length).TrimStart('\', '/')
      $relN = $rel -replace '/', '\'
      $written = $times[$relN]
      if ($relN -eq "steps.log") { $stepsLog.AddRange([string[]]@(Get-Content -LiteralPath $f.FullName)); continue }
      if (@("old_name_uninstall.cmd", "old_name_uninstalled.txt") -contains $relN) { continue }
      if ($relN.StartsWith("logs\")) { $relN = "logs\shard$k\" + $relN.Substring(5) }
      $key = $relN.ToLowerInvariant()
      if ($seen.ContainsKey($key)) { $problems.Add("file $relN was written by shard $($seen[$key]) and shard $k"); continue }
      $seen[$key] = $k
      $dst = Join-Path $out $relN
      $dd = Split-Path -Parent $dst
      if (-not (Test-Path -LiteralPath $dd)) { New-Item -ItemType Directory -Force -Path $dd | Out-Null }
      [System.IO.File]::Copy($f.FullName, $dst, $true)
      if ($written) { [System.IO.File]::SetLastWriteTimeUtc($dst, (New-Object DateTime($written, [DateTimeKind]::Utc))) }
    }
    foreach ($e in @($mans[$k].m.empty_dirs)) { if ($e) { New-Item -ItemType Directory -Force -Path (Join-Path $out $e) | Out-Null } }
  }
  if ($stepsLog.Count -gt 0) { Add-Content -Path (Join-Path $out "steps.log") -Value $stepsLog.ToArray() }
  return @{ problems = @($problems); focus = @($focus); shards = @($summary); outs = @($outs) }
}
