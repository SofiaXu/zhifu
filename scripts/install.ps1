[CmdletBinding()]
param(
 [string]$BinDir = (Join-Path $HOME '.local\bin'),
 [string]$SkillsDir = (Join-Path $HOME '.agents\skills'),
 [string]$DataDir = (Join-Path $HOME '.zhifu'),
 [switch]$AddToPath
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'bin\zhifu.exe'
if (!(Test-Path -LiteralPath $exe)) { $exe = Join-Path $root 'target\release\zhifu.exe' }
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Build first: cargo build --release -p zhifu" }
Get-Command git.exe -ErrorAction Stop | Out-Null
$skills = Get-ChildItem -LiteralPath (Join-Path $root 'skills') -Directory -Filter 'zhifu-*'
$expected = Get-Content -Raw -LiteralPath (Join-Path $root 'skills/manifest.json') | ConvertFrom-Json
if (Compare-Object $expected $skills.Name) { throw 'Inconsistent Skill manifest' }
$assets = Join-Path $root 'web/dist'
$web = Join-Path $BinDir 'zhifu-web'
if ((Test-Path -LiteralPath $web) -and !(Test-Path -LiteralPath (Join-Path $web '.zhifu-managed'))) { throw "Existing unmanaged web directory $web" }
foreach ($s in $skills) {
  $target = Join-Path $SkillsDir $s.Name
  if ((Test-Path -LiteralPath $target) -and !(Test-Path -LiteralPath (Join-Path $target '.zhifu-managed'))) { throw "Existing unmanaged skill $target" }
}
New-Item -ItemType Directory -Path $BinDir,$SkillsDir -Force | Out-Null
$dest = Join-Path $BinDir 'zhifu.exe'
Copy-Item -LiteralPath $exe -Destination $dest -Force
if (Test-Path -LiteralPath (Join-Path $assets 'index.html')) {
  New-Item -ItemType Directory -Path $web -Force | Out-Null
  Set-Content -LiteralPath (Join-Path $web '.zhifu-managed') -Value 1
  Get-ChildItem -LiteralPath $assets | Copy-Item -Destination $web -Recurse -Force
}
& $dest --home $DataDir init
if ($LASTEXITCODE -ne 0) { throw 'Initialization failed' }
foreach ($s in $skills) {
  $target = Join-Path $SkillsDir $s.Name
  New-Item -ItemType Directory -Path $target -Force | Out-Null
  Copy-Item -LiteralPath (Join-Path $s.FullName 'SKILL.md') -Destination $target -Force
  Set-Content -LiteralPath (Join-Path $target '.zhifu-managed') -Value '1'
}
if ($AddToPath) {
  $current = [Environment]::GetEnvironmentVariable('Path','User')
  if (($current -split ';') -notcontains $BinDir) { [Environment]::SetEnvironmentVariable('Path',("$current;$BinDir").Trim(';'),'User') }
}
Write-Output "Installed $dest and $($skills.Count) skills. Include $BinDir in PATH. Restart your harness."
if ($DataDir -ne (Join-Path $HOME '.zhifu')) { Write-Output "Set ZHIFU_HOME to $DataDir for future calls." }
