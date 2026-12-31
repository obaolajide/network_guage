param([string]$Compiler = "$PSScriptRoot\..\target\packaging-tools\inno\ISCC.exe")
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot\..").Path
Push-Location $repo
try {
    & cargo build --release --features desktop --bin datatrace-desktop --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    $version = '0.1.2'
    $release = Join-Path $repo 'dist\release'
    $portable = Join-Path $release "DataTrace-$version-windows-x64"
    New-Item -ItemType Directory -Force -Path $portable | Out-Null
    Copy-Item -LiteralPath 'target\release\datatrace-desktop.exe' -Destination "$portable\DataTrace.exe" -Force
    Copy-Item -LiteralPath 'packaging\README.txt' -Destination "$portable\README.txt" -Force
    Compress-Archive -LiteralPath $portable -DestinationPath "$portable.zip" -Force
    if (-not (Test-Path -LiteralPath $Compiler)) { throw "Inno Setup compiler not found: $Compiler" }
    & $Compiler 'packaging\datatrace.iss'
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }
    $artifacts = @("$portable\DataTrace.exe", "$portable.zip", (Join-Path $release "DataTrace-$version-windows-x64-setup.exe"))
    $hashes = foreach ($file in $artifacts) {
        $hash = Get-FileHash -LiteralPath $file -Algorithm SHA256
        $relative = [IO.Path]::GetRelativePath($release, $file)
        "$($hash.Hash.ToLowerInvariant())  $relative"
    }
    $hashes | Set-Content -LiteralPath (Join-Path $release 'SHA256SUMS.txt') -Encoding utf8
    Get-ChildItem -LiteralPath $release | Select-Object Name,Length
} finally { Pop-Location }
