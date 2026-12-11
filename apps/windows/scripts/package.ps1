# Packages the Windows app for this PC's kind of processor, as the Windows workflow does for
# releases: builds the core optimized, publishes Keystead.exe on its own (with .NET inside
# it; see Keystead.csproj), checks it starts and reports the workspace's version, and zips
# it with its SHA-256 checksum into apps\windows\build\publish:
#
#   powershell -ExecutionPolicy Bypass -File apps\windows\scripts\package.ps1
#
# makes Keystead-<version>-windows-x64.zip on an x64 PC, or -arm64.zip on an ARM PC. Needs
# what build-core.ps1 needs, and the .NET 10 SDK.
param(
    [ValidateSet("x64", "arm64")]
    [string]$Architecture = $(if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x64" })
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
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$zip.sha256", "$hash  $name.zip`n")
Write-Output "Made $zip ($([math]::Round((Get-Item $zip).Length / 1MB)) MB) and its checksum"
