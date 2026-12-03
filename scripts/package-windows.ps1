param(
    [switch]$Offline
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $cargoToml = Get-Content (Join-Path $root "Cargo.toml") -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $version = $Matches[1]
    } else {
        throw "Could not read workspace version from Cargo.toml"
    }

    $cargoExe = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
    if (-not (Test-Path $cargoExe)) {
        $cargoExe = "cargo"
    }

    $buildArgs = @("build", "--release")
    if ($Offline) { $buildArgs += "--offline" }

    Write-Host "Building ytfast v$version (release)..."
    & $cargoExe @buildArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }

    $distDir = Join-Path $root "dist"
    $bundleName = "ytfast-v$version-windows-x86_64-portable"
    $stageDir = Join-Path $distDir $bundleName
    $zipPath = Join-Path $distDir "$bundleName.zip"

    if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    New-Item -ItemType Directory -Path (Join-Path $stageDir "ytfast-data") -Force | Out-Null

    $exeSrc = Join-Path $root "target\release\ytfast.exe"
    Copy-Item $exeSrc (Join-Path $stageDir "ytfast.exe")
    Copy-Item (Join-Path $root "README.md") (Join-Path $stageDir "README.md")
    Copy-Item (Join-Path $root "LICENSE") (Join-Path $stageDir "LICENSE")

    Compress-Archive -Path $stageDir -DestinationPath $zipPath -CompressionLevel Optimal

    $exeHash = (Get-FileHash $exeSrc -Algorithm SHA256).Hash.ToLowerInvariant()
    $zipHash = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $sums = @(
        "$zipHash  $bundleName.zip"
        "$exeHash  ytfast.exe"
    )
    Set-Content -Path (Join-Path $distDir "SHA256SUMS.txt") -Value $sums -Encoding ASCII

    $exeMb = [math]::Round((Get-Item $exeSrc).Length / 1MB, 2)
    $zipMb = [math]::Round((Get-Item $zipPath).Length / 1MB, 2)
    Write-Host "Packaged portable release:"
    Write-Host "  Binary : $exeSrc ($exeMb MB)"
    Write-Host "  Archive: $zipPath ($zipMb MB)"
    Write-Host "  SHA256 : $zipHash"
} finally {
    Pop-Location
}
