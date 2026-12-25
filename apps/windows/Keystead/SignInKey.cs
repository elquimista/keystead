using Keystead.Core;

namespace Keystead;

/// This PC's sign-in key, wherever it's kept: in the TPM (`TpmSigner`), or on a PC without
/// one, in software (`SoftwareSignInKey`).
internal abstract class SignInKey : DeviceSigner, IDisposable
{
    public abstract byte[] PublicKey();
    public abstract byte[] Sign(byte[] message);
    public abstract void Dispose();
}

/// The sign-in key of a PC without a TPM (0.55.0 and later): Ed25519, made and used in the
/// Rust core, which never gives it out. On disk it's only in `device.json`'s `software_keys`,
/// sealed for the Keystead password with the account secret (docs/format.md, "Keys without a
/// security chip"), so it's here only while Keystead is unlocked.
internal sealed class SoftwareSignInKey(SoftwareSigner signer) : SignInKey
{
    public SoftwareSigner Signer { get; } = signer;

    public static SoftwareSignInKey Create() => new(SoftwareSigner.Generate());

    public override byte[] PublicKey() => Signer.PublicKey();

    public override byte[] Sign(byte[] message) => Signer.Sign(message);

    public override void Dispose() => Signer.Dispose();
}
