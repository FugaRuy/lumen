# Downloads the exact tool versions listed in tools.lock.json, verifies each SHA-256,
# and places them in vendor\windows so build.rs packs them into Lumen.exe.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$root = Split-Path -Parent $PSScriptRoot
$lock = Get-Content (Join-Path $root "tools.lock.json") -Raw | ConvertFrom-Json
$dest = Join-Path $root "vendor\windows"
$cache = Join-Path $root ".tool-cache"
New-Item -ItemType Directory -Force $dest, $cache | Out-Null

foreach ($t in $lock.windows) {
  $file = Join-Path $cache $t.name
  if (-not (Test-Path $file)) {
    Write-Host "Downloading $($t.name) $($t.version)..."
    & curl.exe -L --fail --retry 4 --retry-all-errors --silent --show-error -o $file $t.url
    if ($LASTEXITCODE -ne 0) { if (Test-Path $file) { Remove-Item $file -Force }; throw "Download failed: $($t.url)" }
  }
  $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
  if ($t.sha256) {
    if ($hash -ne $t.sha256) {
      Remove-Item $file -Force
      throw "Checksum mismatch for $($t.name): expected $($t.sha256), got $hash. Refusing to build."
    }
    Write-Host "  verified $($t.name)"
  } else {
    Write-Host "::warning::$($t.name) has no pinned checksum yet (sha256=$hash)"
  }
  if ($t.extract) {
    $tmp = Join-Path $cache "unpack"
    if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
    Expand-Archive $file -DestinationPath $tmp
    Get-ChildItem $tmp -Recurse -File |
      Where-Object { (($t.extract -eq "." -and $_.DirectoryName -eq (Resolve-Path $tmp).Path) -or $_.Directory.Name -eq $t.extract) -and -not ($t.skip -contains $_.Name) } |
      ForEach-Object { Copy-Item $_.FullName $dest -Force }
    Remove-Item -Recurse -Force $tmp
  } else {
    Copy-Item $file (Join-Path $dest $t.name) -Force
  }
}
Write-Host "Tools ready in $dest"
