# Downloads the pinned engines, checks their SHA-256 and lays them out in src-tauri/engines.
# Works in Windows PowerShell 5.1 and PowerShell 7.
param([ValidateSet('x64', 'arm64')][string]$Arch = 'x64')

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path $PSScriptRoot
$cache = Join-Path $root ".cache\engines"
$dest = Join-Path $root "src-tauri\engines"
$lock = Get-Content (Join-Path $root 'engines.lock.json') -Raw | ConvertFrom-Json
New-Item -ItemType Directory -Force $cache, $dest | Out-Null

# .NET instead of Get-FileHash, which is missing when 5.1 is started from another shell.
function Get-Sha256($path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($path)
    try { ([BitConverter]::ToString($sha.ComputeHash($stream)) -replace '-').ToLower() }
    finally { $stream.Dispose(); $sha.Dispose() }
}

function Get-Verified($url, $sha256) {
    $file = Join-Path $cache ($sha256.Substring(0, 12) + '-' + (Split-Path $url -Leaf))
    if (-not (Test-Path $file)) {
        Write-Host "  downloading $url"
        & curl.exe -sSfL --retry 3 -o "$file.part" $url
        if ($LASTEXITCODE -ne 0) { throw "Download failed: $url" }
        Move-Item -Force "$file.part" $file
    }
    $actual = Get-Sha256 $file
    if ($actual -ne $sha256) { throw "Checksum mismatch for $file. Expected $sha256, got $actual." }
    $file
}

$wanted = @{}
foreach ($engine in $lock.engines) {
    Write-Host "$($engine.name) $($engine.version) ($Arch)"
    $file = Get-Verified $engine.$Arch.url $engine.$Arch.sha256
    if ($engine.saveAs) {
        Copy-Item -Force $file (Join-Path $dest $engine.saveAs)
        $wanted[$engine.saveAs] = $engine.id
        continue
    }
    $unpacked = Join-Path $cache ("unpacked-" + $engine.$Arch.sha256.Substring(0, 12))
    if (-not (Test-Path (Join-Path $unpacked '.done'))) {
        New-Item -ItemType Directory -Force $unpacked | Out-Null
        # Full path: another tar on PATH may not read .zip files.
        & "$env:SystemRoot\System32\tar.exe" -xf $file -C $unpacked
        if ($LASTEXITCODE -ne 0) { throw "Could not unpack $file" }
        New-Item -ItemType File -Force (Join-Path $unpacked '.done') | Out-Null
    }
    # Archives either have one top folder or start at bin/.
    $base = if (Test-Path (Join-Path $unpacked 'bin')) { $unpacked } else { (Get-ChildItem $unpacked -Directory)[0].FullName }
    foreach ($pattern in $engine.files) {
        $found = @(Get-ChildItem (Join-Path $base $pattern))
        if (-not $found) { throw "$($engine.name): nothing matches $pattern" }
        foreach ($f in $found) {
            Copy-Item -Force $f.FullName $dest
            $wanted[$f.Name] = $engine.id
        }
    }
}

$extra = Get-ChildItem $dest -File | Where-Object { -not $wanted.ContainsKey($_.Name) -and $_.Name -ne 'manifest.json' }
if ($extra) { throw "Unexpected files in ${dest}: $($extra.Name -join ', ')" }

# The app uses this list to check that its engines are intact.
$files = foreach ($name in ($wanted.Keys | Sort-Object)) {
    [ordered]@{ name = $name; engine = $wanted[$name]; sha256 = Get-Sha256 (Join-Path $dest $name) }
}
$json = [ordered]@{ arch = $Arch; files = @($files) } | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText((Join-Path $dest 'manifest.json'), $json)
Write-Host "Done: $($wanted.Count) files in $dest"
