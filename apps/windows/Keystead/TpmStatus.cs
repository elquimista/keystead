using System.Runtime.InteropServices;

namespace Keystead;

/// Whether this PC has a TPM Keystead can keep keys in, and if not, why.
internal enum TpmState
{
    Ready,
    /// Windows finds none: there isn't one, or it's turned off in the PC's UEFI settings.
    Missing,
    /// TPM 1.2, which can't make the P-256 keys Keystead signs in with.
    TooOld,
    /// There's one, but Windows can't use it now, as before it's been set up.
    NotReady,
}

internal static class TpmStatus
{
#if DEBUG
    /// `--notpm`: as on a PC without one, or with one in another state.
    internal static TpmState? Pretended { get; set; }
#endif

    public static TpmState Now()
    {
#if DEBUG
        if (Pretended is { } pretended)
        {
            return pretended;
        }
#endif
        try
        {
            // Not zero is TBS_E_TPM_NOT_FOUND, or that Windows' TPM service isn't there.
            var found = Tbsi_GetDeviceInfo((uint)Marshal.SizeOf<DeviceInfo>(), out var info) == 0;
            return found && info.TpmVersion == 1 ? TpmState.TooOld
                : TpmSigner.IsAvailable() ? TpmState.Ready
                : found ? TpmState.NotReady
                : TpmState.Missing;
        }
        catch (Exception error) when (error is DllNotFoundException or EntryPointNotFoundException)
        {
            return TpmState.Missing;
        }
    }

    /// Microsoft's "Enable TPM 2.0 on your PC".
    public const string HelpPage =
        "https://support.microsoft.com/windows/enable-tpm-2-0-on-your-pc-1fd5a332-360d-4f46-a1e7-ae6b0c90645c";

    /// What's wrong, as the choice page's heading says it.
    public static string Title(TpmState state) => state switch
    {
        TpmState.TooOld => "This PC's security chip is too old",
        TpmState.NotReady => "Windows can't use this PC's security chip",
        _ => "This PC's security chip isn't available",
    };

    /// What it means and what to do about it.
    public static string Help(TpmState state) => state switch
    {
        TpmState.TooOld =>
            "Keystead keeps a PC's keys in its TPM, a security chip, so they can't be copied. This PC has a TPM 1.2, "
                + "which can't make the keys Keystead uses. Some PCs can switch theirs to TPM 2.0, in their UEFI (BIOS) "
                + "settings or with an update from their maker.",
        TpmState.NotReady =>
            "Keystead keeps a PC's keys in its TPM, a security chip, so they can't be copied. This PC has one, but "
                + "Windows can't use it right now. Windows Security says why, under Device security › Security "
                + "processor details.",
        _ => "Keystead keeps a PC's keys in its TPM, a security chip, so they can't be copied. Windows can't find one "
            + "here, but it may only be turned off: look for TPM, Intel PTT or AMD fTPM in the PC's UEFI (BIOS) settings.",
    };

    [StructLayout(LayoutKind.Sequential)]
    private struct DeviceInfo
    {
        public uint StructVersion;
        public uint TpmVersion;
        public uint TpmInterfaceType;
        public uint TpmImpRevision;
    }

    [DllImport("tbs.dll", ExactSpelling = true)]
    private static extern uint Tbsi_GetDeviceInfo(uint size, out DeviceInfo info);
}
