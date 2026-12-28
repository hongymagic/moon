using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;

#if First
[assembly: AssemblyInformationalVersion("2026.01.01-1")]
#elif Third
[assembly: AssemblyInformationalVersion("2026.01.03-1")]
#else
[assembly: AssemblyInformationalVersion("2026.01.02-1")]
#endif

internal static class UpdateBuild
{
    internal static bool Protected;
    internal static readonly string Architecture = "x64";
    internal static string Version = "2026.01.02-1";
    internal static string Sequence = "2";
    internal static string Commit = new string('b', 40);
}

internal static class LiveUpgradeTests
{
    [DllImport("advapi32.dll")]
    static extern int RegOverridePredefKey(IntPtr hive, IntPtr target);

    const string FirstVersion = "2026.01.01-1";
    static readonly string Images = AppDomain.CurrentDomain.BaseDirectory;
    static readonly string Install = Path.Combine(Images, "Moon");
    static readonly string Previous = Path.Combine(Install, ".moon-previous");
    static readonly string Daemon = Path.Combine(Install, "moon.exe");
    static readonly string Settings = Path.Combine(Install, "moon-settings.exe");

    static void Assert(bool ok, string message)
    {
        if (!ok) throw new InvalidDataException(message);
    }

    static void Run(string action)
    {
        LiveUpgrade.Run("live-" + action, Install);
    }

    static void Refuse(string action)
    {
        try { Run(action); }
        catch (IOException) { return; }
        catch (InvalidDataException) { return; }
        throw new InvalidOperationException("Unexpected success for live-" + action);
    }

    static void WhileMapped(string image, Action test)
    {
        using (var child = Process.Start(new ProcessStartInfo {
            FileName = image, Arguments = "hold", UseShellExecute = false,
            RedirectStandardInput = true, RedirectStandardOutput = true, CreateNoWindow = true
        }))
        {
            try
            {
                // Process.Start can return before the CLR has opened the assembly.
                // Do not rename it until the child has entered its hold loop.
                var ready = child.StandardOutput.ReadLineAsync();
                if (!ready.Wait(10000)) throw new TimeoutException("Mapped test image did not start.");
                Assert(ready.Result == "ready" && !child.HasExited, "Mapped test image exited during startup.");
                test();
                Assert(!child.HasExited, "Setup stopped a mapped image.");
            }
            finally
            {
                child.StandardInput.Close();
                if (!child.WaitForExit(10000)) throw new TimeoutException("Could not release test image.");
            }
        }
    }

    static void AssertInstalled(RegistryKey key, string version, string sequence, string floor)
    {
        foreach (string path in new[] { Daemon, Settings })
            Assert(FileVersionInfo.GetVersionInfo(path).ProductVersion == version, "Image version mismatch.");
        Assert((string)key.GetValue("UpdateVersion") == version &&
            (string)key.GetValue("UpdateSequence") == sequence && (string)key.GetValue("UpdateFloor") == floor,
            "Release identity or floor mismatch.");
        Assert(key.GetValue("PendingUpdate") == null && !Directory.Exists(Previous), "Incomplete cleanup.");
    }

    static void Trial(RegistryKey key)
    {
        Run("prepare");
        Run("activate");
        Assert(key.GetValue("PendingUpdate") == null, "Premature desktop notification.");
        Run("commit");
        Assert((string)key.GetValue("PendingUpdate") == UpdateBuild.Version &&
            (string)key.GetValue("UpdateStatus") == "pending" && key.GetValue("UpdateFailures") == null,
            "Missing desktop notification or retry reset.");
        Assert(long.Parse((string)key.GetValue("UpdateNext")) - long.Parse((string)key.GetValue("PendingSince")) ==
            TimeSpan.FromMinutes(30).Ticks, "An upgrade did not schedule the next check in 30 minutes.");
        Refuse("prepare");
    }

    static void TestHealth(RegistryKey key)
    {
        long since = long.Parse((string)key.GetValue("PendingSince"));
        string version = UpdateBuild.Version;
        const string health = @"Software\MoonWM\UpdateHealth";
        bool confirmed;
        using (var current = Registry.CurrentUser.CreateSubKey(health))
        {
            current.SetValue("User", version + ":confirmed");
            Assert(!TrialHealth.Rejected(Install, version, since, out confirmed) && confirmed, "Missing user health.");
            current.SetValue("User", version + ":rejected");
            Assert(TrialHealth.Rejected(Install, version, since, out confirmed) && !confirmed, "Missing user rejection.");
            current.SetValue("User", new string('x', 4096));
            Assert(!TrialHealth.Rejected(Install, version, since, out confirmed) && !confirmed, "Unexpected malformed result.");
        }

        var users = new IntPtr(unchecked((int)0x80000003));
        using (var accounts = Registry.CurrentUser.CreateSubKey("Accounts"))
        {
            Assert(RegOverridePredefKey(users, accounts.Handle.DangerousGetHandle()) == 0, "Failed to isolate HKU.");
            UpdateBuild.Protected = true;
            try
            {
                string sid = System.Security.Principal.WindowsIdentity.GetCurrent().User.Value;
                using (var other = accounts.CreateSubKey(@"S-1-5-21-1-2-3-1234\" + health))
                using (var owner = accounts.CreateSubKey(sid + "\\" + health))
                {
                    other.SetValue("Machine", version + ":rejected");
                    Assert(!TrialHealth.Rejected(Install, version, since, out confirmed), "Unrelated account rejected an update.");
                    owner.SetValue("Machine", version + ":rejected");
                    Assert(TrialHealth.Rejected(Install, version, since, out confirmed), "Previous owner could not reject.");
                    Assert(!TrialHealth.Rejected(Install, version, 0, out confirmed), "Newly launched process rejected an update.");
                    owner.SetValue("Machine", version + ":confirmed");
                    Assert(!TrialHealth.Rejected(Install, version, since, out confirmed) && confirmed, "Machine receipt mismatch.");
                }
            }
            finally
            {
                UpdateBuild.Protected = false;
                Assert(RegOverridePredefKey(users, IntPtr.Zero) == 0, "HKU cleanup failed.");
            }
        }
    }

    static void Test(RegistryKey key)
    {
        Directory.CreateDirectory(Install);
        foreach (string path in new[] { Daemon, Settings })
        {
            File.Copy(Path.Combine(Images, "First.exe"), path);
            File.Copy(Path.Combine(Images, "Next.exe"), Path.Combine(Images, Path.GetFileName(path)));
        }
        key.SetValue("Directory", Install);
        key.SetValue("UpdateVersion", FirstVersion);
        key.SetValue("UpdateSequence", "1");
        key.SetValue("UpdateFloor", "1");
        key.SetValue("UpdateCommit", new string('a', 40));
        key.SetValue("UpdateArchitecture", "arm64");
        Refuse("prepare");
        key.SetValue("UpdateArchitecture", "x64");
        key.SetValue("UpdateFailures", 2);
        Run("check");
        Run("prepare");
        WhileMapped(Settings, delegate {
            Run("activate");
            Run("recover");
        });
        AssertInstalled(key, FirstVersion, "1", "1");
        WhileMapped(Daemon, delegate {
            // Simulate power loss between renaming the first image and moving its replacement.
            Run("prepare");
            using (var journal = key.OpenSubKey("LiveUpgrade", true)) journal.SetValue("Phase", "moving");
            File.Move(Settings, Path.Combine(Previous, "moon-settings.exe"));
            Refuse("reset");
            Run("recover");
            AssertInstalled(key, FirstVersion, "1", "1");
            Run("prepare");
            Run("activate");
            Run("recover");
            AssertInstalled(key, FirstVersion, "1", "1");
            Trial(key);
            TestHealth(key);
            key.DeleteValue("PendingUpdate");
            Run("recover");
            Run("finalize");
            Assert((string)key.GetValue("PendingUpdate") == UpdateBuild.Version, "Retired a running backup.");
            WhileMapped(Daemon, delegate { Refuse("reject"); });
            WhileMapped(Settings, delegate { Refuse("reject"); });
            Run("reject");
            AssertInstalled(key, FirstVersion, "1", "2");
            Refuse("prepare");
        });
        // Model another installation accepting a successful handoff.
        key.SetValue("UpdateFloor", "1");
        WhileMapped(Settings, delegate {
            Trial(key);
            Refuse("uninstall");
            Run("finalize");
            AssertInstalled(key, UpdateBuild.Version, "2", "2");
            Run("recover");
            Assert(Directory.GetFiles(Install, ".moon-settings-*.previous").Length == 1, "Retired Settings lost.");
            Refuse("manual");
            Refuse("uninstall");
            WhileMapped(Settings, delegate {
                foreach (string name in new[] { "moon.exe", "moon-settings.exe" })
                    File.Copy(Path.Combine(Images, "Third.exe"), Path.Combine(Images, name), true);
                UpdateBuild.Version = "2026.01.03-1";
                UpdateBuild.Sequence = "3";
                UpdateBuild.Commit = new string('c', 40);
                Trial(key);
                Run("finalize");
                AssertInstalled(key, UpdateBuild.Version, "3", "3");
                Assert(Directory.GetFiles(Install, ".moon-settings-*.previous").Length == 2, "Lost a mapped generation.");
            });
            Run("recover");
            Assert(Directory.GetFiles(Install, ".moon-settings-*.previous").Length == 1, "Collected the wrong generation.");
        });
        Run("recover");
        Assert(Directory.GetFiles(Install, ".moon-settings-*.previous").Length == 0, "Retired Settings not collected.");
        Run("uninstall");
        Refuse("prepare");
        Run("manual");
        Run("reset");
        AssertInstalled(key, UpdateBuild.Version, "3", "3");
        Run("remove");
        Assert(key.ValueCount == 1 && key.SubKeyCount == 0, "Removal left update state.");

        // Pre-updater native installs recorded their directory and PATH ownership.
        // Only a manual setup can establish the first trusted release identity.
        key.SetValue("PathAdded", 1);
        Run("recover");
        Refuse("check");
        Run("manual");
        Run("reset");
        AssertInstalled(key, UpdateBuild.Version, "3", "3");
        Assert((string)key.GetValue("UpdateCommit") == UpdateBuild.Commit &&
            (string)key.GetValue("UpdateArchitecture") == UpdateBuild.Architecture &&
            (string)key.GetValue("Directory") == Install && (int)key.GetValue("PathAdded") == 1,
            "Manual upgrade did not preserve the existing registration.");
        Refuse("check");
        Run("manual");
        UpdateBuild.Sequence = "2";
        Refuse("manual");
        UpdateBuild.Sequence = "3";
        UpdateBuild.Commit = new string('d', 40);
        Refuse("manual");
    }

    static int Main(string[] args)
    {
        if (args.Length > 0 && args[0] == "hold")
        {
            Console.WriteLine("ready");
            Console.ReadLine();
            return 0;
        }
        var hkcu = new IntPtr(unchecked((int)0x80000001));
        string scratch = @"Software\MoonUpgradeTest-" + Guid.NewGuid().ToString("N");
        try
        {
            using (var isolated = Registry.CurrentUser.CreateSubKey(scratch))
            {
                Assert(RegOverridePredefKey(hkcu, isolated.Handle.DangerousGetHandle()) == 0, "Registry isolation failed.");
                try
                {
                    using (var key = isolated.CreateSubKey(@"Software\MoonWM\UserInstall")) Test(key);
                }
                finally { Assert(RegOverridePredefKey(hkcu, IntPtr.Zero) == 0, "Registry cleanup failed."); }
            }
            Console.WriteLine("Verified initial update registration, health ownership, live activation, mapped-image rollback, interrupted moves, replay and three Settings generations.");
            return 0;
        }
        catch (Exception error) { Console.Error.WriteLine(error); return 1; }
        finally { Registry.CurrentUser.DeleteSubKeyTree(scratch, false); }
    }
}
