# Windows Hello prototype

Checks the Windows unlock design before any Windows app is built. A Windows Hello key
(`KeyCredentialManager`) can only sign, not decrypt, so the app signs a fixed random
challenge after Windows Hello's prompt and derives the key that wraps the account secret
from the signature (HKDF-SHA256, then XChaCha20-Poly1305, bound to the key's public key).
That works only if the signature is identical every time. Windows Hello keys are RSA with
PKCS#1 v1.5 signatures, which are deterministic by design; this checks it on real hardware.

It runs on Windows 10 or 11 with Windows Hello set up (a fingerprint, a face or just a
PIN). On any other system it only says so; `cargo test -p keystead-proto-windows-hello`
tests the part that doesn't need Windows anywhere.

## Running it

Install Rust with [rustup](https://rustup.rs) (it also offers the Visual Studio build
tools it needs), clone the repository, then in it:

```powershell
cargo run -p keystead-proto-windows-hello -- info     # Windows Hello available?
cargo run -p keystead-proto-windows-hello -- setup    # create the key, seal a new secret
cargo run -p keystead-proto-windows-hello -- unlock   # sign again, open it, timings
cargo run -p keystead-proto-windows-hello -- repeat   # sign twice in a row, compare
cargo run -p keystead-proto-windows-hello -- reset    # delete the key and the data
```

Each `setup`, `unlock` and `repeat` shows Windows Hello's prompt. It may open behind the
terminal: look for it in the taskbar. Run them on the desktop: over SSH, which runs in
Windows' background session, the prompt can't appear and they wait forever (`info` works).

Data lives in `%LOCALAPPDATA%\KeysteadPrototype\state.json` (override with
`KEYSTEAD_PROTO_DIR`): the challenge, the sealed secret and digests. The account secret
itself is never stored, only a digest to compare after unwrapping, and the signature is
never stored at all.

## What to try, and what it tells us

1. `info`, `setup`, then `unlock` a few times: each `unlock` must say "Unlocked". If one
   says the signature isn't the one setup made, the design doesn't work on that PC.
2. `repeat`: the two signatures in one run must be identical.
3. `unlock` after restarting Windows, and after signing in with another method (PIN
   instead of a fingerprint, say): the key and its signatures should stay the same.
4. Change the Windows Hello PIN (Settings › Accounts › Sign-in options), then `unlock`:
   it should still work, as the key survives a PIN change.
5. Use "I forgot my PIN" to reset it, then `unlock`: the key is expected to be gone, as
   the design doc says. The device would then go through the new-device flow.
6. Over Remote Desktop, `unlock` is expected to fail, as Windows Hello can't prompt
   there; the design doc plans a passphrase fallback for those users.

`setup` also prints the key's type and the signature's length (RSA and 256 bytes for
RSA 2048). The server accepts device keys of Ed25519 and ECDSA P-256 only, so an RSA key
there decides how a Windows app signs in: see the Windows notes in the design doc.

## Results

**9 December 2026**, Windows 11 Pro 26H2 (build 26300) for ARM64 in a UTM virtual machine
on an Apple silicon Mac, with UTM's software TPM 2.0 and a PIN only:

- The key is RSA 2048, with 256-byte signatures.
- `setup`, then `unlock`: unlocked. The signature was the same in a separate run, so the
  design works here.
- With no PIN set up, `info` says Windows Hello isn't available and `setup` can't create
  the key. With User Account Control off, so the terminal ran as Administrator, it worked
  once the PIN was set up.

Not yet tried: `repeat`, items 3 to 6 above, and a PC with a hardware TPM.
