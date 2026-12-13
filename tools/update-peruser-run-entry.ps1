# Update or remove HKCU\Software\Microsoft\Windows\CurrentVersion\Run entries
# pointing at an old per-user Orgtree.exe after switching to an all-users install.
#
# ASCII ONLY, DELIBERATELY. Windows PowerShell 5.1 reads a .ps1 without a BOM as
# ANSI. Also avoids New-Object generic lists, $matches, [IO.Path]::Combine, and
# [string]::Equals to stay safe under 32-bit and 64-bit Windows PowerShell 5.1.
[CmdletBinding()]
param(
  [string] $OldExecutablePath,
  [string] $NewExecutablePath,
  [string] $SettingsPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RunSubKey = 'Software\Microsoft\Windows\CurrentVersion\Run'

function Get-PerUserRunValues {
  $result = @{}
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:RunSubKey, $false)
  if ($null -eq $key) { return $result }
  try {
    foreach ($name in @($key.GetValueNames())) {
      $result[$name] = $key.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    }
  } finally {
    $key.Dispose()
  }
  return $result
}

function Set-PerUserRunValue([string] $Name, [string] $Value) {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:RunSubKey, $true)
  if ($null -eq $key) { throw 'Could not open HKCU Run key for writing.' }
  try {
    $key.SetValue($Name, $Value, [Microsoft.Win32.RegistryValueKind]::String)
  } finally {
    $key.Dispose()
  }
}

function Remove-PerUserRunValue([string] $Name) {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:RunSubKey, $true)
  if ($null -eq $key) { return }
  try {
    $key.DeleteValue($Name, $false)
  } finally {
    $key.Dispose()
  }
}

function Read-PerUserStartupChoice([string] $Path) {
  $target = $Path
  if ([string]::IsNullOrWhiteSpace($target) -and $env:APPDATA) {
    $target = Join-Path -Path $env:APPDATA -ChildPath 'Orgtree v2\desktop-settings.json'
  }
  if (-not [string]::IsNullOrWhiteSpace($target) -and [IO.File]::Exists($target)) {
    try {
      $parsed = [IO.File]::ReadAllText($target) | ConvertFrom-Json
      if ($null -ne $parsed -and $null -ne $parsed.PSObject.Properties['startAtLogin']) {
        $val = $parsed.startAtLogin
        if ($val -is [bool]) { return [bool]$val }
      }
    } catch {
      # Unreadable or malformed settings fall back to the default preference below.
    }
  }
  # Matches apps/desktop/main/policy.ts DEFAULT_PREFERENCES.startAtLogin and
  # tools/boot-engine-task.ps1 Get-OperatorStartupChoice fallback.
  return $true
}

function Split-PerUserRunCommand([string] $Raw) {
  if ([string]::IsNullOrWhiteSpace($Raw)) { return $null }
  $trimmed = $Raw.TrimStart()
  $exe = ''
  $rest = ''
  if ($trimmed.StartsWith('"')) {
    $close = $trimmed.IndexOf('"', 1)
    if ($close -le 1) { return $null }
    $exe = $trimmed.Substring(1, $close - 1)
    $rest = $trimmed.Substring($close + 1)
  } else {
    $rx = [regex]::Match($trimmed, '^(?<exe>.+?\.exe)(?<rest>(?:\s+.*)?)$', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    if ($rx.Success) {
      $exe = $rx.Groups['exe'].Value
      $rest = $rx.Groups['rest'].Value
    } else {
      $space = $trimmed.IndexOf(' ')
      if ($space -gt 0) {
        $exe = $trimmed.Substring(0, $space)
        $rest = $trimmed.Substring($space)
      } else {
        $exe = $trimmed
        $rest = ''
      }
    }
  }
  if ([string]::IsNullOrWhiteSpace($exe)) { return $null }
  try {
    $canon = [IO.Path]::GetFullPath($exe).ToUpperInvariant()
  } catch {
    return $null
  }
  return @{ ExeCanon = $canon; Rest = $rest }
}

function Invoke-PerUserRunUpdate {
  param(
    [Parameter(Mandatory = $true)]
    [string] $OldExecutablePath,
    [Parameter(Mandatory = $true)]
    [string] $NewExecutablePath,
    [string] $SettingsPath = ''
  )

  if ([string]::IsNullOrWhiteSpace($OldExecutablePath)) { throw 'OldExecutablePath is required.' }
  if ([string]::IsNullOrWhiteSpace($NewExecutablePath)) { throw 'NewExecutablePath is required.' }

  $oldCanon = [IO.Path]::GetFullPath($OldExecutablePath).ToUpperInvariant()
  $newFull = [IO.Path]::GetFullPath($NewExecutablePath)
  $startAtLogin = Read-PerUserStartupChoice $SettingsPath
  $values = Get-PerUserRunValues
  $rewritten = 0
  $removed = 0

  foreach ($name in @($values.Keys)) {
    $raw = $values[$name]
    if (-not ($raw -is [string])) { continue }
    $parsed = Split-PerUserRunCommand $raw
    if ($null -eq $parsed) { continue }
    if ($parsed.ExeCanon -cne $oldCanon) { continue }
    if ($startAtLogin) {
      $updated = '"' + $newFull + '"' + $parsed.Rest
      Set-PerUserRunValue -Name $name -Value $updated
      $rewritten++
    } else {
      Remove-PerUserRunValue -Name $name
      $removed++
    }
  }

  $flagText = if ($startAtLogin) { 'true' } else { 'false' }
  return ("ok|rewritten={0};removed={1};startAtLogin={2}" -f $rewritten, $removed, $flagText)
}

if ($MyInvocation.InvocationName -ne '.') {
  try {
    $summary = Invoke-PerUserRunUpdate -OldExecutablePath $OldExecutablePath -NewExecutablePath $NewExecutablePath -SettingsPath $SettingsPath
    [Console]::Out.WriteLine($summary)
    exit 0
  } catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
  }
}
