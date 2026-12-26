using System.Security.Cryptography;
using Keystead.Core;

namespace Keystead;

/// Moving an account between devices without the Recovery Kit, as the Mac app does: this PC
/// joins an account another device has, with the line that device shows; or this PC adds
/// another device to its account. Either way, the device that has the account checks the
/// code the new one shows, then sends the account sealed for it.
internal sealed partial class AppModel
{
    // MARK: Adding this PC to an account another device has

    private string? joiningCode;
    /// While this PC waits for its account from the other device: the code to type there.
    public string? JoiningCode
    {
        get => joiningCode;
        private set => Set(ref joiningCode, value);
    }

    private CancellationTokenSource? joinWait;

    /// Adds this PC to an account another device already has, with the line that device
    /// shows: shows the code to type there, waits for the account (ten minutes at most),
    /// then sets up the way recovering does, with the line's owner, and Windows Hello asks
    /// twice.
    public async Task AddThisPcAsync(string line)
    {
        Message = null;
        line = line.Trim();
        if (await MissingAsync() is { } missing)
        {
            Message = missing;
            return;
        }
        joinWait?.Cancel();
        var wait = new CancellationTokenSource();
        joinWait = wait;
        DeviceJoin? join = null;
        byte[]? received = null;
        try
        {
            Show("Reaching your server…");
            join = await Task.Run(() => DeviceJoin.Start(line, Environment.MachineName));
            JoiningCode = join.Code();
            Phase = Phase.AddingThisPc;
            var deadline = DateTime.UtcNow + TimeSpan.FromMinutes(10);
            var joining = join;
            while ((received = await Task.Run(joining.Poll, wait.Token)) is null)
            {
                if (DateTime.UtcNow > deadline)
                {
                    throw new TimeoutException("Nothing arrived in ten minutes. Start again on your other device.");
                }
                await Task.Delay(TimeSpan.FromSeconds(2), wait.Token);
            }
            wait.Token.ThrowIfCancellationRequested();
        }
        catch (Exception error)
        {
            if (received is not null)
            {
                CryptographicOperations.ZeroMemory(received);
            }
            join?.Dispose();
            JoiningCode = null;
            Message = error switch
            {
                OperationCanceledException => null,
                CoreException.InvalidInput => "That doesn't look like a line from your other device. Paste the whole "
                    + "line it shows, starting with “keystead add-device”.",
                TimeoutException => error.Message,
                _ => Describe(error),
            };
            Phase = Phase.AddThisPc;
            return;
        }
        JoiningCode = null;
        // If setting up doesn't work out, this page is where to start again.
        Phase = Phase.AddThisPc;
        if (join is not { } joined || received is null)
        {
            return;
        }
        using (joined)
        {
            // Starts from what the other device had seen, so it turns away what that one would.
            await EnrollAsync("Adding this PC…", (key, deviceId, signer) =>
                joined.Finish(store.ProfilePath, key, deviceId, Environment.MachineName, signer), received);
        }
    }

    /// Stops waiting for the other device.
    public void CancelAddingThisPc() => joinWait?.Cancel();

    // MARK: Adding another device to this account

    private bool addingDevice;
    /// The Add a device dialog shows.
    public bool AddingDevice
    {
        get => addingDevice;
        private set => Set(ref addingDevice, value);
    }

    private string? addDeviceLine;
    /// The line to paste on the new device; null while it's being made.
    public string? AddDeviceLine
    {
        get => addDeviceLine;
        private set => Set(ref addDeviceLine, value);
    }

    private string? newDeviceName;
    /// The new device's name, once it has joined with the line.
    public string? NewDeviceName
    {
        get => newDeviceName;
        private set => Set(ref newDeviceName, value);
    }

    private string? addDeviceError;
    /// Why adding the device didn't work, shown in the dialog.
    public string? AddDeviceError
    {
        get => addDeviceError;
        private set => Set(ref addDeviceError, value);
    }

    private bool sendingAccount;
    public bool SendingAccount
    {
        get => sendingAccount;
        private set => Set(ref sendingAccount, value);
    }

    private CancellationTokenSource? newDeviceWait;

    /// Starts adding another device: makes the line to paste there, then asks every two
    /// seconds whether the device has joined with it.
    public async Task StartAddingDeviceAsync()
    {
        var open = vault;
        if (open is null && !IsDemo)
        {
            return;
        }
        Message = null;
        newDeviceWait?.Cancel();
        var wait = new CancellationTokenSource();
        newDeviceWait = wait;
        AddDeviceLine = null;
        NewDeviceName = null;
        AddDeviceError = null;
        AddingDevice = true;
        try
        {
#if DEBUG
            if (isDemo)
            {
                AddDeviceLine = DemoAddDeviceLine;
                await Task.Delay(TimeSpan.FromSeconds(4), wait.Token);
                NewDeviceName = DemoNewDevice;
                return;
            }
#endif
            AddDeviceLine = await Task.Run(open!.StartAddingDevice);
            while (true)
            {
                wait.Token.ThrowIfCancellationRequested();
                var name = await Task.Run(open.NewDevice);
                wait.Token.ThrowIfCancellationRequested();
                if (name is not null)
                {
                    NewDeviceName = name;
                    return;
                }
                await Task.Delay(TimeSpan.FromSeconds(2), wait.Token);
            }
        }
        catch (Exception error)
        {
            if (!wait.IsCancellationRequested)
            {
                AddDeviceError = Describe(error);
            }
        }
    }

    /// Sends this account to the new device, sealed for it, if `code` is the one it shows.
    /// Windows Hello asks first, as it unwraps the account secret. A wrong code changes
    /// nothing, to try again.
    public async Task SendAccountAsync(string code)
    {
        if (NewDeviceName is null || SendingAccount)
        {
            return;
        }
        AddDeviceError = null;
        SendingAccount = true;
        byte[]? secret = null;
        try
        {
            string name;
#if DEBUG
            if (isDemo)
            {
                name = DemoNewDevice;
            }
            else
#endif
            {
                if (vault is not { } open)
                {
                    return;
                }
                secret = await OpenSecretAsync(store.Load(), "send your account to your new device");
                if (secret is null)
                {
                    // Why, in the dialog, which covers the window's message bar.
                    AddDeviceError = Message;
                    Message = null;
                    return;
                }
                var unwrapped = secret;
                name = await Task.Run(() => open.SendAccountToNewDevice(code.Trim(), unwrapped));
            }
            // Sent: the transfer is done, so closing doesn't cancel it.
            newDeviceWait?.Cancel();
            ResetAddingDevice();
            Noted($"Sent your account to {name}. It adds itself in a moment.", secret: false);
            _ = WatchForNewDeviceAsync();
        }
        catch (Exception error)
        {
            AddDeviceError = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
        }
        finally
        {
            if (secret is not null)
            {
                CryptographicOperations.ZeroMemory(secret);
            }
            SendingAccount = false;
        }
    }

    /// After sending the account: the new device registers itself once its own Windows
    /// Hello or Touch ID prompts are answered, which can take a while, so the device list is
    /// fetched again every few seconds until it shows a device it didn't, for up to two
    /// minutes, or until Keystead locks.
    private async Task WatchForNewDeviceAsync()
    {
        var opened = vault;
        var known = Devices.Select(device => device.Id).ToHashSet();
        for (var tries = 0; tries < 40; tries++)
        {
            await Task.Delay(TimeSpan.FromSeconds(3));
            if (opened is null || vault != opened)
            {
                return;
            }
            await LoadDevicesAsync();
            if (Devices.Any(device => !known.Contains(device.Id)))
            {
                return;
            }
        }
    }

    /// Closes the dialog without sending; the line stops working.
    public void CancelAddingDevice()
    {
        if (!AddingDevice)
        {
            return;
        }
        newDeviceWait?.Cancel();
        ResetAddingDevice();
        if (vault is { } open)
        {
            _ = Task.Run(() =>
            {
                try
                {
                    open.CancelAddingDevice();
                }
                catch (Exception)
                {
                    // It expires on its own in ten minutes.
                }
            });
        }
    }

    /// Copies the code this PC shows while it waits, to paste on the other device. It isn't
    /// secret, only checks which device the account goes to, so it's copied as it is, and a
    /// shared clipboard may carry it to the other device. False, saying why, if it couldn't be.
    public async Task<bool> CopyJoiningCodeAsync()
    {
        if (JoiningCode is not { } code)
        {
            return false;
        }
        Message = null;
        var problem = await clipboard.CopyPlainAsync(code);
        if (JoiningCode == code)
        {
            Message = problem;
        }
        return problem is null;
    }

    /// Copies the line, the way secrets are copied: to this PC only, and cleared after 30
    /// seconds. The dialog says so if it couldn't be.
    public async Task CopyAddDeviceLineAsync()
    {
        if (AddDeviceLine is not { } line)
        {
            return;
        }
        var problem = await clipboard.CopyAsync(line);
        if (AddDeviceLine != line)
        {
            return;
        }
        AddDeviceError = problem;
        if (problem is null)
        {
            Noted("Copied the line for your new device.", secret: true);
        }
    }

    /// Locking closes the dialog: the vault that started it closes too.
    private void ForgetAddingDevice()
    {
        newDeviceWait?.Cancel();
        ResetAddingDevice();
    }

    private void ResetAddingDevice()
    {
        AddingDevice = false;
        AddDeviceLine = null;
        NewDeviceName = null;
        AddDeviceError = null;
    }

#if DEBUG
    private const string DemoAddDeviceLine =
        "keystead add-device https://keys.example.com Qh5bMqdKvaJzJWde-ibpjJIar5ey9rAXIAhPOK1F4NA --owner 1a2b-3c4d-5e6f-7a8b";
    private const string DemoNewDevice = "Sam's MacBook Air";

    /// The waiting page with a made-up code, for snapshots.
    public void ShowDemoJoining() => JoiningCode = "e0df-9242-f81b-7272-aa2f";

    /// The Add a device dialog, waiting for the new device or with it joined, for snapshots.
    public void ShowDemoAddDevice(bool joined)
    {
        AddingDevice = true;
        AddDeviceLine = DemoAddDeviceLine;
        NewDeviceName = joined ? DemoNewDevice : null;
    }
#endif
}
