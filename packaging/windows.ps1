$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
$exe = (Resolve-Path (Join-Path $target 'release/quicktagger.exe')).Path
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Path dist -Force | Out-Null
$archive = 'dist/wix314-binaries.zip'
if (!(Test-Path $archive)) {
    Invoke-WebRequest 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $archive
}
if ((Get-FileHash $archive).Hash -ne '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31') {
    throw 'WiX compiler checksum mismatch'
}
Expand-Archive $archive dist/wix -Force
& dist/wix/candle.exe -nologo "-dExecutable=$exe" "-dVersion=$version" -out dist/QuickTagger.wixobj packaging/windows.wxs
if ($LASTEXITCODE) { throw 'WiX compilation failed' }
& dist/wix/light.exe -nologo -ext dist/wix/WixUIExtension.dll -cultures:en-us -sice:ICE91 -out dist/QuickTagger-Windows-x64.msi dist/QuickTagger.wixobj
if ($LASTEXITCODE) { throw 'WiX linking failed' }
