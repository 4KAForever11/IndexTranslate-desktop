$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --locked -p index-native --release
    if ($LASTEXITCODE) { throw 'Native build failed' }
    $meta = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    $version = ($meta.packages | Where-Object name -eq 'index-native').version
    $name = "IndexTranslate-native-$version-win64"
    $dir = New-Item -ItemType Directory -Force -Path "build/$name"
    Copy-Item "$($meta.target_directory)/release/index-native.exe" "$dir/index-native.exe"
    Copy-Item "$dir/index-native.exe" "build/$name.exe"
    $exeHash = (Get-FileHash "$dir/index-native.exe").Hash
    "$exeHash  $name.exe" | Set-Content -Encoding ascii "build/$name.exe.sha256"
    Copy-Item PREVIEW.md "$dir/README.md"
    $zip = "$dir.zip"
    Compress-Archive -LiteralPath "$dir/index-native.exe","$dir/README.md" -DestinationPath $zip -Force
    $hash = (Get-FileHash $zip).Hash
    "$hash  $name.zip" | Set-Content -Encoding ascii "$zip.sha256"
    $check = New-Item -ItemType Directory -Path "build/check-$([guid]::NewGuid())"
    Expand-Archive -LiteralPath $zip -DestinationPath $check
    if ((Get-FileHash "$check/index-native.exe").Hash -ne (Get-FileHash "$dir/index-native.exe").Hash) { throw 'Archive mismatch' }
    $env:INDEX_TRANSLATE_SMOKE_IMAGES = $check.FullName
    & "$check/index-native.exe" --smoke-test | Out-Null
    if ($LASTEXITCODE -or (Get-ChildItem $check -Filter 'native-*.png').Count -ne 8) { throw 'Smoke check failed. Close other preview instances before testing.' }
    Get-Item $zip | Select-Object FullName,Length
    Write-Output "SHA256 $hash"
    Write-Output "Smoke images $check"
} finally {
    Pop-Location
}
