$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path "core" | Out-Null

$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest" -Headers @{ "User-Agent" = "FlowProxy-CI" }
$asset = $rel.assets | Where-Object {
  $_.name -match '^mihomo-windows-amd64.*\.zip$' -and $_.name -notmatch 'go120|go122'
} | Select-Object -First 1

Write-Host "Embedding mihomo: $($asset.name) ($($rel.tag_name))"
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile "mihomo.zip" -MaximumRetryCount 3
if ($asset.digest -ne "sha256:$((Get-FileHash mihomo.zip -Algorithm SHA256).Hash)") { throw "Core checksum mismatch" }
Expand-Archive -Path "mihomo.zip" -DestinationPath "mihomo_tmp" -Force
$exe = Get-ChildItem -Path "mihomo_tmp" -Filter "*.exe" -Recurse | Select-Object -First 1
Move-Item -Force $exe.FullName "core\mihomo.exe"
Remove-Item -Force "mihomo.zip"
Remove-Item -Recurse -Force "mihomo_tmp"


$release = Invoke-RestMethod "https://api.github.com/repos/MetaCubeX/meta-rules-dat/releases/tags/latest"
$asset = $release.assets | Where-Object name -eq "geoip.metadb"
Invoke-WebRequest $asset.browser_download_url -OutFile "core/Country.mmdb" -MaximumRetryCount 3
$hash = (Get-FileHash "core/Country.mmdb" -Algorithm SHA256).Hash
if ($asset.digest -ne "sha256:$hash") { throw "GeoIP database checksum mismatch" }
