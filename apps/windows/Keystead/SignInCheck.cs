using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Keystead.Core;

namespace Keystead;

/// Checks the Windows app's whole chain with a server that's just been set up: a sign-in key
/// in the TPM, the Rust core through its C# bindings, claiming the server, adding a login,
/// then opening the vault again with the same key, syncing and reading the login back. The
/// account secret stays in memory; the key, the profile and its folder are deleted at the
/// end. It says what each step did, never a password.
internal static class SignInCheck
{
    /// Runs every step, telling `report` about each; true if all of them worked.
    public static bool Run(string server, string setupCode, string name, Action<string> report)
    {
        report($"Keystead core {KeysteadFfiMethods.CoreVersion()}, .NET {Environment.Version}, "
            + $"{RuntimeInformation.ProcessArchitecture} process");
        if (!TpmSigner.IsAvailable())
        {
            report("FAILED: this PC has no TPM that Windows can keep keys in");
            return false;
        }

        // The account secret wrapped as Windows Hello's signature wraps it, with a stand-in
        // for the signature (Windows Hello would ask): only the same one opens it again.
        var standIn = RandomNumberGenerator.GetBytes(256);
        var helloChallenge = RandomNumberGenerator.GetBytes(32);
        var helloKey = RandomNumberGenerator.GetBytes(270);
        var someSecret = RandomNumberGenerator.GetBytes(32);
        var wrappedSecret = KeysteadFfiMethods.WrapForWindowsHello(someSecret, standIn, helloChallenge, helloKey);
        var reopened = KeysteadFfiMethods.UnwrapForWindowsHello(wrappedSecret, standIn, helloChallenge, helloKey);
        var otherFails = false;
        try
        {
            KeysteadFfiMethods.UnwrapForWindowsHello(
                wrappedSecret, RandomNumberGenerator.GetBytes(256), helloChallenge, helloKey);
        }
        catch (CoreException.Failed)
        {
            otherFails = true;
        }
        if (!reopened.AsSpan().SequenceEqual(someSecret) || !otherFails)
        {
            report($"FAILED wrapping for Windows Hello: reopened {reopened.AsSpan().SequenceEqual(someSecret)}, "
                + $"another signature refused {otherFails}");
            return false;
        }
        CryptographicOperations.ZeroMemory(someSecret);
        CryptographicOperations.ZeroMemory(reopened);
        report("Wrapped an account secret for Windows Hello; it opens with the same signature only");

        var deviceId = KeysteadFfiMethods.NewDeviceId();
        // Its own name, apart from any device's sign-in key (see AppIdentity).
        var keyName = $"Keystead check key {deviceId}";
        var folder = Path.Combine(Path.GetTempPath(), "KeysteadCheck-" + Guid.NewGuid().ToString("N"));
        var profile = Path.Combine(folder, "profile.json");
        var secret = RandomNumberGenerator.GetBytes(32);
        var password = Convert.ToBase64String(RandomNumberGenerator.GetBytes(18));
        var step = "making the sign-in key";
        try
        {
            var watch = Stopwatch.StartNew();
            string loginId;
            using (var signer = TpmSigner.Create(keyName))
            {
                report($"Made a P-256 sign-in key in the TPM in {Ms(watch)}; "
                    + (signer.IsNotExportable ? "it can't be exported" : "WARNING: it can be exported"));

                step = "claiming the server";
                watch.Restart();
                using var vault = Vault.Setup(
                    profile, server, setupCode, name, secret, deviceId, Environment.MachineName, signer);
                var me = vault.Identity();
                report($"Claimed {me.Server} as {me.Name}{(me.IsOwner ? ", the owner" : "")}, in {Ms(watch)}");

                step = "adding a login";
                watch.Restart();
                loginId = vault.AddLogin(null, TestLogin(password));
                report($"Added a login in {Ms(watch)}");
            }

            step = "opening the vault again";
            watch.Restart();
            using (var signer = TpmSigner.Open(keyName))
            using (var vault = Vault.Open(profile, secret, signer))
            {
                report($"Opened the vault again with the same TPM key in {Ms(watch)}");

                step = "syncing";
                watch.Restart();
                var synced = vault.Sync();
                report($"Signed in again and synced in {Ms(watch)}: {synced.Received} received, "
                    + $"{synced.Rejected} turned away");

                step = "reading the login back";
                var listed = vault.Items().Any(login => login.Id == loginId);
                var same = vault.Password(loginId) == password;
                if (!listed || !same)
                {
                    report($"FAILED {step}: listed {listed}, same password {same}");
                    return false;
                }
                report("The login is listed, and its password reads back as it was saved");
            }

            report("PASSED");
            return true;
        }
        catch (Exception error)
        {
            report($"FAILED {step}: {Describe(error)}");
            return false;
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
            TpmSigner.Delete(keyName);
            if (Directory.Exists(folder))
            {
                Directory.Delete(folder, recursive: true);
            }
        }
    }

    private static LoginFields TestLogin(string password) => new(
        Name: "Windows check", Username: "check@example.com", Url: "https://example.com",
        Password: password, Notes: "", OneTimeCode: "", Fields: [], Description: "",
        PasswordLabel: "", TileColor: "", TileIcon: "", TileImage: null, SignIn: "",
        SignInLogin: "", Related: []);

    private static string Describe(Exception error) => error switch
    {
        CoreException.Failed failed => failed.message,
        CoreException.InvalidInput invalid => invalid.message,
        _ => error.Message,
    };

    private static string Ms(Stopwatch watch) => $"{watch.Elapsed.TotalMilliseconds:0} ms";
}
