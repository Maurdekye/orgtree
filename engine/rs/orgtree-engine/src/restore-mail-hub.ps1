# Puts back the mail hub database that Orgtree saved before upgrading it.
#
# Use it after going back to an earlier Orgtree whose mail hub says its database
# is newer than it understands. Orgtree must be running.
#   Right-click this file, "Run with PowerShell".
# Mail that arrived after the copy was made is not in the copy. The newer
# database is kept under another name; nothing is deleted. The hub keeps its
# signing key, so that a later update goes on with it.
param([string]$Copy = '', [string]$PgBin = '', [switch]$Yes)
$ErrorActionPreference = 'Stop'
$code = 1
function Say($t) { Write-Host $t }
try {
    $here = $PSScriptRoot
    $cluster = Join-Path (Split-Path $here -Parent) 'pg\cluster'
    $attach = Get-Content -Raw -LiteralPath (Join-Path $cluster 'pg-attach.json') | ConvertFrom-Json
    $creds = Get-Content -Raw -LiteralPath (Join-Path $cluster 'secrets\credentials.json') | ConvertFrom-Json
    if (-not $PgBin) {
        $server = Get-CimInstance Win32_Process -Filter "ProcessId=$($attach.postmaster_pid)"
        if ($server -and $server.ExecutablePath -like '*postgres.exe') { $PgBin = Split-Path $server.ExecutablePath -Parent }
    }
    if (-not $PgBin) { throw 'Start Orgtree first, then run this again.' }
    if (-not $Copy) {
        # The newest copy that the installed mail hub can open: it said which version it understands when it refused.
        $knows = [int]::MaxValue
        $log = Join-Path (Split-Path $here -Parent) 'mailhub\hub.log'
        if (Test-Path -LiteralPath $log) {
            $said = Get-Content -LiteralPath $log -Tail 400 | Select-String 'newer than this hub understands \((\d+)\)' | Select-Object -Last 1
            if ($said) { $knows = [int]$said.Matches[0].Groups[1].Value }
        }
        $all = @(Get-ChildItem -LiteralPath $here -Filter 'mail-hub-schema-*.dump' | Where-Object { $_.Name -match '^mail-hub-schema-(\d+)-(\d{8}-\d{6})\.dump$' } |
            ForEach-Object { [pscustomobject]@{ Path = $_.FullName; Schema = [int]$Matches[1]; At = $Matches[2] } })
        if (-not $all) { throw "There is no saved copy in $here." }
        $found = $all | Where-Object { $_.Schema -le $knows } | Sort-Object At | Select-Object -Last 1
        if (-not $found) { throw "No saved copy in $here is old enough for the mail hub of this Orgtree." }
        $Copy = $found.Path
    }
    if (-not (Test-Path -LiteralPath $Copy)) { throw "$Copy is not there." }
    $hub = 'orgtree_mailhub'
    $admin = $attach.admin_role
    $env:PGPASSWORD = $creds.$admin
    $to = @('-h', '127.0.0.1', '-p', "$($attach.port)", '-U', $admin, '-w')
    function Sql($db, $q) {
        $out = & (Join-Path $PgBin 'psql.exe') @to -X -q -A -t -v ON_ERROR_STOP=1 -d $db -c $q
        if ($LASTEXITCODE -ne 0) { throw 'The database refused a step; nothing was replaced.' }
        $out
    }
    $busy = [int](Sql 'postgres' "SELECT count(*) FROM pg_stat_activity WHERE datname='$hub'")
    if ($busy -gt 0) { throw 'The mail hub is running on the newer database. This is only for an earlier Orgtree whose mail hub does not start.' }
    Say "Saved copy:  $Copy"
    Say 'Mail that arrived after this copy was made will not be in it.'
    if (-not $Yes) { if ((Read-Host 'Type yes to put it back') -ne 'yes') { throw 'Nothing was changed.' } }
    $stamp = Get-Date -Format 'yyyyMMddHHmmss'
    $new = "${hub}_restore_$stamp"
    Sql 'postgres' "CREATE DATABASE $new OWNER $hub TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'" | Out-Null
    & (Join-Path $PgBin 'pg_restore.exe') @to --no-owner --role=$hub --exit-on-error -d $new $Copy
    if ($LASTEXITCODE -ne 0) { Sql 'postgres' "DROP DATABASE $new" | Out-Null; throw 'The copy could not be loaded; nothing was replaced.' }
    # The signing key the newer hub made: other apps know this hub by it. Both of its tables or neither, and only
    # for the same hub; the mail is put back either way.
    $key = 'none'
    $file = Join-Path $here "signing-key-$stamp.tmp"
    try {
        $tables = "SELECT to_regclass('mailhub.route_signing') IS NOT NULL AND to_regclass('mailhub.route_public_keys') IS NOT NULL"
        if ((Sql $hub $tables) -eq 't' -and [int](Sql $hub 'SELECT count(*) FROM mailhub.route_signing') -gt 0) {
            $key = 'lost'
            $id = "SELECT v #>> '{}' FROM mailhub.hub_meta WHERE k = 'hub_id'"
            $was = Sql $hub $id
            if ($was -and $was -eq (Sql $new $id)) {
                & (Join-Path $PgBin 'pg_dump.exe') @to --format=custom --table=mailhub.route_signing --table=mailhub.route_public_keys --file $file -d $hub
                if ($LASTEXITCODE -eq 0) {
                    & (Join-Path $PgBin 'pg_restore.exe') @to --no-owner --no-acl --role=$hub --clean --if-exists --single-transaction --exit-on-error -d $new $file
                    if ($LASTEXITCODE -eq 0) { $key = 'kept' }
                }
            }
        }
    } catch { $key = 'lost' }
    finally { if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force } }
    Sql 'postgres' "ALTER DATABASE $hub RENAME TO ${hub}_newer_$stamp" | Out-Null
    try { Sql 'postgres' "ALTER DATABASE $new RENAME TO $hub" | Out-Null }
    catch { Sql 'postgres' "ALTER DATABASE ${hub}_newer_$stamp RENAME TO $hub" | Out-Null; throw }
    Say "Done. The newer database is kept as ${hub}_newer_$stamp."
    if ($key -eq 'kept') { Say "The hub's signing key is kept for a later update." }
    if ($key -eq 'lost') { Say "The hub's signing key could not be kept. After a later update, others use this hub as a single hub until they remove its connection and add it again." }
    Say 'Restart Orgtree: its mail hub starts on the restored database.'
    $code = 0
} catch { Say "Not done: $($_.Exception.Message)" }
finally { $env:PGPASSWORD = $null }
if (-not $Yes) { Read-Host 'Press Enter to close' | Out-Null }
exit $code
