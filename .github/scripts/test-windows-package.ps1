param([Parameter(Mandatory)][string] $Binary)
$ErrorActionPreference = 'Stop'

# Both the executable directory and the working directory must be free of core/ overrides.
$isolated = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))
$exe = Join-Path $isolated.FullName "FlowProxy-windows-x64.exe"
Copy-Item -LiteralPath $Binary -Destination $exe
Push-Location $isolated.FullName
try {
    $init = '{"jsonrpc":"2.0","id":1,"method":"initialize"}' | & $exe --mcp | ConvertFrom-Json
    if (!$init.result.serverInfo.version) { throw "Missing MCP version" }
    if ($env:GITHUB_REF_TYPE -eq "tag" -and $env:GITHUB_REF_NAME -ne "v$($init.result.serverInfo.version)") { throw "Tag and binary differ" }
    $result = '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"diagnose_network","arguments":{}}}' | & $exe --mcp | ConvertFrom-Json
    if (!$result.result.content -or $result.result.isError) { throw "Missing diagnostics" }
    $homeDir = Join-Path $env:APPDATA "FlowProxy"
    $core = Join-Path $homeDir "core/mihomo.exe"
    foreach ($file in @($core, "$homeDir/Country.mmdb")) {
        if (!(Test-Path -LiteralPath $file)) { throw "Missing packaged resource $file" }
    }
    @("geox-url:", "  mmdb: http://127.0.0.1:1/unavailable", "rules:", "  - GEOIP,CN,DIRECT", "  - MATCH,REJECT") | Set-Content "$homeDir/test.yaml"
    & $core -t -d $homeDir -f "$homeDir/test.yaml"
    if ($LASTEXITCODE -ne 0) { throw "Offline GeoIP test failed" }
} finally {
    Pop-Location
}
