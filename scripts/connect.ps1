# 仅在本次 Codex 会话中挂载 Olympus。
param(
    [Parameter(Mandatory)][ValidatePattern('^[\p{L}\p{N}_-]+$')][string]$Workspace,
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
if ($Workspace -eq 'demo') { throw '演示库不允许交接' }
$folder = Split-Path -Parent $PSScriptRoot
$binary = if ($IsWindows) { 'Olympus.exe' } else { 'olympus' }
$program = (Get-Item -LiteralPath (Join-Path $folder $binary)).FullName
$client = Get-Command -Name codex -CommandType Application,ExternalScript | Select-Object -First 1
$command = ConvertTo-Json -Compress -InputObject $program
$name = ConvertTo-Json -Compress -InputObject $Workspace
$settings = "command=$command,args=[`"--workspace`",$name,`"mcp`"],startup_timeout_sec=90"
if ($env:OLYMPUS_HOME) {
    $store = ConvertTo-Json -Compress -InputObject $env:OLYMPUS_HOME
    $settings += ",env={OLYMPUS_HOME=$store}"
}
$session = @(
    '-c', "mcp_servers.olympus={$settings}",
    '-c', 'features.shell_tool=false',
    '-c', 'features.unified_exec=false',
    '-c', 'features.multi_agent=false',
    '-c', 'web_search="disabled"',
    '-c', 'analytics.enabled=false',
    '-c', 'history.persistence="none"'
)
if ($Check) {
    & $client.Source @session mcp get olympus --json
} else {
    & $client.Source @session --sandbox read-only
}
exit $LASTEXITCODE
