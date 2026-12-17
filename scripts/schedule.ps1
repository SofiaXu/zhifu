[CmdletBinding()]
param(
 [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9_-]{1,60}$')][string]$Name,
 [ValidateSet('Register','Run','Pause','Resume','Remove')][string]$Action = 'Register',
 [string]$At = '20:00'
)
$ErrorActionPreference='Stop'
$task = "Zhifu-$Name"
$env:PATH = "$(Join-Path $HOME '.local\bin');$env:PATH"
if ($Action -eq 'Run') {
  $env:ZHIFU_MAINTENANCE='1'
  $plan = zhifu schedule preview $Name | ConvertFrom-Json
  if ($LASTEXITCODE -ne 0 -or $plan.job.agent -ne 'codex') { throw 'Missing Codex job' }
  $dir = (zhifu doctor | ConvertFrom-Json).home
  $opts = @('exec','--ephemeral','--skip-git-repo-check','--sandbox','workspace-write','-C',$dir)
  if ($plan.job.model) { $opts += @('--model',$plan.job.model) }
  & codex @opts $plan.prompt
  exit $LASTEXITCODE
}
if ($Action -eq 'Register') {
  $plan = zhifu schedule preview $Name | ConvertFrom-Json
  if ($plan.job.backend -ne 'windows' -or $plan.job.agent -ne 'codex') {throw 'Expected a windows Codex job'}
  if (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue) { throw 'Existing scheduled task. Use Remove before registering again.' }
  $engine = (Get-Process -Id $PID).Path
  $job = New-ScheduledTaskAction -Execute $engine -Argument ("-NoProfile -WindowStyle Hidden -File ""$PSCommandPath"" -Name $Name -Action Run")
  $trigger = New-ScheduledTaskTrigger -Daily -At ([DateTime]::ParseExact($At,'HH:mm',$null))
  $settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Minutes $plan.job.minutes)
  Register-ScheduledTask -TaskName $task -Action $job -Trigger $trigger -Settings $settings | Out-Null
  zhifu schedule bind $Name $task
} elseif ($Action -eq 'Pause') {
  Disable-ScheduledTask -TaskName $task | Out-Null
  zhifu schedule pause $Name
} elseif ($Action -eq 'Resume') {
  Enable-ScheduledTask -TaskName $task | Out-Null
  zhifu schedule resume $Name
} else {
  Unregister-ScheduledTask -TaskName $task -Confirm:$false
  zhifu schedule cancel $Name
}
if ($LASTEXITCODE -ne 0) { throw 'Check host registration and local job status' }
