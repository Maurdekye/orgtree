# Installs a built Orgtree installer on a THROWAWAY CI RUNNER, checks the invite file types, opens one file of each
# kind the way a double-click does, and uninstalls. Never run this on a machine anyone uses.
#
# Hard failures: installation, version, file types registered, file types gone after uninstalling.
# Opening the files is reported as "NOT CHECKED" when the app itself doesn't come up on the runner.
param(
  [Parameter(Mandatory = $true)][string]$Installer,
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string]$WorkDir
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'file-types-check.ps1 runs only on a GitHub Actions runner' }
New-Item -ItemType Directory -Force $WorkDir | Out-Null
$script:bad = 0
function Check([string]$What, [bool]$Ok, $Detail = '') {
  if (-not $Ok) { $script:bad++ }
  $line = "$(if ($Ok) { 'PASS' } else { 'FAIL' })  $What  $Detail"
  Write-Host $line
  Add-Content (Join-Path $WorkDir 'result.txt') $line
}

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Assoc {
  [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)] static extern int AssocQueryStringW(int f, int s, string a, string e, StringBuilder o, ref uint n);
  // ASSOCF_NOTRUNCATE | ASSOCF_INIT_IGNOREUNKNOWN: without the second, Windows answers with its "Open with" program
  public static string Of(string ext, int what) { uint n = 1024; var b = new StringBuilder(1024); int r = AssocQueryStringW(0x20 | 0x400, what, ext, null, b, ref n); return r == 0 ? b.ToString() : ""; }
}
'@
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\Orgtree'
$app = Join-Path $installDir 'Orgtree.exe'
$types = @(
  @{ ext = '.org-invite'; id = 'Orgtree.OrgInvite'; name = 'Orgtree invite (org access)' },
  @{ ext = '.orgtree-invite'; id = 'Orgtree.OrgtreeInvite'; name = 'Orgtree invite (full access)' }
)
function Default-Of([string]$Key) { if (Test-Path -LiteralPath $Key) { [string](Get-Item -LiteralPath $Key).GetValue('') } else { '' } }

foreach ($t in $types) { Check "before: $($t.ext) belongs to nobody" (-not [Assoc]::Of($t.ext, 2)) }

Write-Host '=== Silent installation for this user'
$setup = Join-Path $WorkDir (Split-Path $Installer -Leaf)
Copy-Item $Installer $setup -Force
$p = Start-Process -FilePath $setup -ArgumentList '/S' -PassThru -Wait
Check 'the installer ends without an error' ($p.ExitCode -eq 0) "exit $($p.ExitCode)"
if (-not (Test-Path $app)) { throw "Not installed: $app" }
$product = (Get-Item $app).VersionInfo.ProductVersion
Check "the installed version is $Version" ($product -eq $Version -or $product -like "$Version.*") $product
$entry = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' | Where-Object { "$($_.DisplayName)" -like 'Orgtree*' } | Select-Object -First 1
Check 'Windows lists it with that version' ("$($entry.DisplayVersion)" -eq $Version) "$($entry.DisplayName) $($entry.DisplayVersion)"

Write-Host '=== File types'
foreach ($t in $types) {
  $c = 'HKCU:\Software\Classes'
  Check "$($t.ext) is registered to Orgtree" ((Default-Of "$c\$($t.ext)") -eq $t.id) (Default-Of "$c\$($t.ext)")
  Check "$($t.ext) has its name" ((Default-Of "$c\$($t.id)") -eq $t.name) (Default-Of "$c\$($t.id)")
  $command = Default-Of "$c\$($t.id)\shell\open\command"
  Check "$($t.ext) opens with the installed Orgtree" ($command -eq "`"$app`" `"%1`"") $command
  $exe = [Assoc]::Of($t.ext, 2)
  Check "Windows itself answers Orgtree for $($t.ext)" ($exe -eq $app) $exe
}

Write-Host '=== Opening one file of each kind'
# Synthetic: the code belongs to no engine and the address leads nowhere. Nothing is connected.
$files = Join-Path $WorkDir 'files'
New-Item -ItemType Directory -Force $files | Out-Null
$spec = foreach ($t in $types) {
  $full = $t.ext -eq '.orgtree-invite'
  $org = if ($full) { 'Check Full Org' } else { 'Check Single Org' }
  $path = Join-Path $files "check$($t.ext)"
  [ordered]@{
    format = 'orgtree-invite'; version = 1
    install = [ordered]@{ name = 'CI-CHECK'; kind = 'headless'; id = [guid]::NewGuid().ToString(); orgtree = $Version }
    access = $(if ($full) { 'full' } else { 'org' }); organizations = @(@{ name = $org }); addresses = @('http://127.0.0.1:9')
    invite = [guid]::NewGuid().ToString(); code = 'oti1_' + ('0' * 26); expires_at = (Get-Date).ToUniversalTime().AddDays(1).ToString('yyyy-MM-ddTHH:mm:ssZ')
  } | ConvertTo-Json -Depth 5 | Set-Content $path -Encoding utf8
  [ordered]@{ path = $path; org = $org; badge = $(if ($full) { 'Full access' } else { 'Org access' }) }
}
$specFile = Join-Path $WorkDir 'files.json'
ConvertTo-Json @($spec) | Set-Content $specFile -Encoding utf8
# The job is elevated, and PostgreSQL refuses an elevated start: a basic-user token, as in launch-smoke.ps1.
& runas.exe /trustlevel:0x20000 "$app --remote-debugging-port=9333"
node (Join-Path $PSScriptRoot 'file-types-open.mjs') $specFile 9333 $WorkDir
$opened = $LASTEXITCODE
if ($opened -eq 3) {
  Write-Host '::warning::NOT CHECKED: the app did not come up on this runner, so opening a file was not tried'
  Add-Content (Join-Path $WorkDir 'result.txt') 'NOT CHECKED  opening a file: the app did not come up on this runner'
} else { Check 'a double-click on each kind opens its window in Orgtree' ($opened -eq 0) "exit $opened" }

Write-Host '=== Uninstalling'
# only what runs from the folder this script installed
Get-Process | Where-Object { $path = try { $_.Path } catch { $null }; $path -and $path.StartsWith($installDir, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 5
$un = Get-ChildItem $installDir -Filter 'Uninstall*.exe' | Select-Object -First 1
if (-not $un) { throw 'No uninstaller' }
Start-Process -FilePath $un.FullName -ArgumentList '/S' -Wait
# the uninstaller goes on from a copy of itself
$until = (Get-Date).AddSeconds(180)
while ((Get-Date) -lt $until -and ((Test-Path $app) -or (Test-Path 'HKCU:\Software\Classes\Orgtree.OrgtreeInvite'))) { Start-Sleep -Seconds 2 }
Check 'the program is gone' (-not (Test-Path $app))
foreach ($t in $types) {
  $c = 'HKCU:\Software\Classes'
  $list = if (Test-Path "$c\$($t.ext)\OpenWithProgids") { (Get-Item "$c\$($t.ext)\OpenWithProgids").GetValueNames() } else { @() }
  Check "$($t.ext) no longer names Orgtree" (-not (Default-Of "$c\$($t.ext)") -and -not (Test-Path "$c\$($t.id)") -and $list -notcontains $t.id) "[$(Default-Of "$c\$($t.ext)")] [$list]"
  Check "Windows knows no program for $($t.ext)" (-not [Assoc]::Of($t.ext, 2)) ([Assoc]::Of($t.ext, 2))
}
if ($script:bad) { throw "$($script:bad) check(s) failed" }
Write-Host 'All checks passed'
exit 0 # not the last program's own
