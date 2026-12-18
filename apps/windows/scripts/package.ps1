# Packages the Windows app for this PC's kind of processor, as the Windows workflow does for
# releases: builds the core optimized, publishes Keystead.exe on its own (with .NET inside
# it; see Keystead.csproj), checks it starts and reports the workspace's version, and zips
# it with its SHA-256 checksum into apps\windows\build\publish; then publishes it again as a
# folder, checks that too, and makes its installer, also with its checksum:
#
#   powershell -ExecutionPolicy Bypass -File apps\windows\scripts\package.ps1
#
# makes Keystead-<version>-windows-x64.zip and Keystead-<version>-windows-x64-setup.exe on an
# x64 PC, or -arm64 on an ARM PC. Needs what build-core.ps1 needs, the .NET 10 SDK and Inno
# Setup 6 (`winget install JRSoftware.InnoSetup`; its ISCC.exe, or the one -Iscc names).
param(
    [ValidateSet("x64", "arm64")]
    [string]$Architecture = $(if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x64" }),
    # Inno Setup's compiler; found where Inno Setup installs it when not given.
    [string]$Iscc = ""
)
$ErrorActionPreference = "Stop"

$repo = (Resolve-Path "$PSScriptRoot\..\..\..").Path
$version = (Select-String -Path "$repo\Cargo.toml" -Pattern '^version = "([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$name = "Keystead-$version-windows-$Architecture"

& "$PSScriptRoot\build-core.ps1" -Configuration Release

$exeFolder = Join-Path $repo "apps\windows\build\win-$Architecture"
if (Test-Path $exeFolder) { Remove-Item -Recurse -Force $exeFolder }
dotnet publish "$repo\apps\windows\Keystead\Keystead.csproj" -c Release -r "win-$Architecture" `
    -o $exeFolder -nologo -v quiet
if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }
$exe = Join-Path $exeFolder "Keystead.exe"

# Starting it loads the core from inside it, so a core built for another processor, or
# missing, fails here rather than on someone's PC.
$reported = (& $exe --version | Out-String).Trim()
$processor = if ($Architecture -eq "arm64") { "Arm64" } else { "X64" }
$expected = "Keystead $version, core $version, $processor"
if ($LASTEXITCODE -ne 0 -or $reported -ne $expected) {
    throw "Keystead.exe --version said ""$reported"" (exit code $LASTEXITCODE), not ""$expected"""
}
Write-Output $reported

$publish = Join-Path $repo "apps\windows\build\publish"
New-Item -ItemType Directory -Force $publish | Out-Null
$zip = Join-Path $publish "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $exe -DestinationPath $zip -CompressionLevel Optimal
# As shasum -a 256 writes it on the Mac, so `shasum -a 256 -c` checks it there too.
function Write-Checksum($file) {
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$file.sha256", "$hash  $(Split-Path $file -Leaf)`n")
}
Write-Checksum $zip
Write-Output "Made $zip ($([math]::Round((Get-Item $zip).Length / 1MB)) MB) and its checksum"

# The installer's app: the same, as a folder rather than one file, so it starts without
# unpacking itself to %TEMP%.
$appFolder = Join-Path $repo "apps\windows\build\win-$Architecture-folder"
if (Test-Path $appFolder) { Remove-Item -Recurse -Force $appFolder }
dotnet publish "$repo\apps\windows\Keystead\Keystead.csproj" -c Release -r "win-$Architecture" `
    -p:PublishSingleFile=false -o $appFolder -nologo -v quiet
if ($LASTEXITCODE -ne 0) { throw "dotnet publish of the installer's folder failed" }
$reported = (& (Join-Path $appFolder "Keystead.exe") --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $reported -ne $expected) {
    throw "The installer's Keystead.exe --version said ""$reported"" (exit code $LASTEXITCODE), not ""$expected"""
}

if ($Iscc -eq "") {
    $Iscc = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc -or -not (Test-Path $Iscc)) {
    throw "Inno Setup 6's ISCC.exe isn't installed: winget install JRSoftware.InnoSetup, or pass -Iscc"
}
# Windows' file version has four numbers and no pre-release part: 0.50.0-rc.1 is 0.50.0.0.
$fileVersion = ($version -split "-")[0] + ".0"
$setup = Join-Path $publish "$name-setup.exe"
if (Test-Path $setup) { Remove-Item -Force $setup }
& $Iscc /Q "/DVersion=$version" "/DFileVersion=$fileVersion" "/DArch=$Architecture" `
    "/DSource=$appFolder" "/DOutputDir=$publish" "$repo\apps\windows\installer\Keystead.iss"
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $setup)) { throw "Inno Setup didn't make $setup" }
Write-Checksum $setup
Write-Output "Made $setup ($([math]::Round((Get-Item $setup).Length / 1MB)) MB) and its checksum"
