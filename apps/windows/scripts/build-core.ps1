# Builds the Rust core (keystead-ffi) for this PC and regenerates the C# bindings to it, as
# apps/macos/scripts/build-core.sh does for the Mac. Run it before building the app, and
# again whenever the core changes:
#
#   apps\windows\scripts\build-core.ps1                        # for Debug builds
#   apps\windows\scripts\build-core.ps1 -Configuration Release # optimized, for Release
#
# Needs Rust (rustup, with the Visual Studio C++ build tools) and uniffi-bindgen-cs at the
# version matching the workspace's UniFFI (see apps/windows/README.md).
param(
    [ValidateSet("Debug", "Release")]
    [string]$Configuration = "Debug"
)
$ErrorActionPreference = "Stop"

$repo = (Resolve-Path "$PSScriptRoot\..\..\..").Path
# Release builds use the `app` profile, with link-time optimization, as the Mac's do.
$cargoProfile = if ($Configuration -eq "Release") { "app" } else { "dev" }
$folder = if ($Configuration -eq "Release") { "app" } else { "debug" }

# ring, which TLS uses, builds with Clang for ARM64 Windows: the Build Tools' own (their
# "C++ Clang tools for Windows" component), which isn't on PATH by itself.
if (-not (Get-Command clang -ErrorAction SilentlyContinue)) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "ARM64" } else { "x64" }
    $clang = & $vswhere -latest -products * -find "VC\Tools\Llvm\$arch\bin\clang.exe" | Select-Object -First 1
    if ($clang) {
        $env:Path = (Split-Path $clang) + ";" + $env:Path
    }
    elseif ($arch -eq "ARM64") {
        throw "Clang isn't installed: add the Build Tools' ""C++ Clang tools for Windows"" component (see apps\windows\README.md)"
    }
}

Push-Location $repo
try {
    cargo build --quiet --profile $cargoProfile -p keystead-ffi
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $library = Join-Path $repo "target\$folder\keystead_ffi.dll"

    $generated = Join-Path $repo "apps\windows\Keystead\Generated"
    uniffi-bindgen-cs --library $library --out-dir $generated
    if ($LASTEXITCODE -ne 0) { throw "uniffi-bindgen-cs failed" }
    Write-Output "Built $library and the C# bindings in $generated"
}
finally {
    Pop-Location
}
