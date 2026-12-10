# Keystead for Windows

The Windows app: WPF on .NET 10, with the same Rust core as the Mac app and the CLI,
through UniFFI's C# bindings. For now it's a skeleton that proves the chain end to end; the
real windows come next.

As on the Mac, the app holds no client logic of its own. It supplies the account secret
(unlocking with Windows Hello, as `prototypes/windows-hello` checks) and the device's
sign-in key, `TpmSigner`: an ECDSA P-256 key in the TPM, through Windows' Platform Crypto
Provider, which can't be exported. The server takes it as it takes the Mac's Secure Enclave
key.

## Building

On a Windows 10 or 11 PC, ARM64 or x64, with:

- [Rust](https://rustup.rs) and the Visual Studio 2022 Build Tools with the C++ workload
  (ARM64 tools too on an ARM PC), and on ARM64 their "C++ Clang tools for Windows"
  component: `ring`, which TLS uses, builds with Clang there;
- the .NET 10 SDK (`winget install Microsoft.DotNet.SDK.10`);
- the C# bindings generator at the version matching the workspace's UniFFI (0.32.2):

  ```powershell
  cargo install uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag "v0.12.1+v0.32.2" --locked
  ```

Then, in the repository:

```powershell
powershell -ExecutionPolicy Bypass -File apps\windows\scripts\build-core.ps1
dotnet build apps\windows\Keystead\Keystead.csproj
```

`build-core.ps1` builds `keystead_ffi.dll` and writes the bindings to
`Keystead\Generated` (not committed, as on the Mac); run it again whenever the core changes.
`-Configuration Release` builds the core optimized, for `dotnet build -c Release`.
`-ExecutionPolicy Bypass` lets Windows run the script this once, without changing its setting.

The generated bindings need `AllowUnsafeBlocks`, as UniFFI's scaffolding needs `unsafe` in
`keystead-ffi`; the app's own code doesn't use it.

## Checking it without the window

With a server that's just been set up, such as one started on another port for the check:

```powershell
$out = "$env:TEMP\keystead-check.txt"
Start-Process apps\windows\Keystead\bin\Debug\net10.0-windows\Keystead.exe `
  -ArgumentList '--check', 'http://127.0.0.1:18090', '<setup code>' `
  -Wait -RedirectStandardOutput $out
Get-Content $out
```

It makes a sign-in key in the TPM, claims the server, adds a login, opens the vault again
with the same key, syncs and reads the login back, printing each step and `PASSED`, or
`FAILED` and why (exit code 1). It deletes the key, the profile and its folder afterwards;
the server stays claimed, so use a throwaway one. The window has the same check.

`--snapshot <file.png>` draws the window to a picture and quits.

From a Mac, the throwaway server can stay on the Mac's localhost: `ssh -R
18090:127.0.0.1:18090 <user>@<pc>` makes it `127.0.0.1:18090` on the PC for that
connection. Windows Hello's prompts and the window need the PC's desktop, not an SSH
session; the check works over SSH, as it never asks.
