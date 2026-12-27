using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;

// The selected installer is another copy of this probe. Its only setup action
// is to record the arguments in its private working directory.
[assembly: AssemblyInformationalVersion("2026.12.06-0")]
internal static class UpdateBuild
{
    internal static readonly bool Protected = false;
    internal static readonly string Architecture = "x64";
    internal static readonly string Version = "2026.12.05-0";
    internal static readonly string Sequence = "42";
    internal static readonly string Commit = new string('a', 40);
    internal static string Modulus;
}

internal static class UpdateCheckTests
{
    [DllImport("advapi32.dll")]
    static extern int RegOverridePredefKey(IntPtr hive, IntPtr target);

    static void Require(bool condition, string reason)
    {
        if (!condition) throw new InvalidDataException(reason);
    }

    static void Check(RegistryKey install)
    {
        string directory = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
        string asset = Path.Combine(directory, ".feed", "moon-2026.12.06-0-windows-x64-user-setup.exe");
        string receipt = Path.Combine(directory, "launch.txt");
        install.SetValue("Directory", directory);
        LiveUpgrade.Run("live-reset", directory);
        install.SetValue("UpdateFloor", "43");
        MoonUpdate.Check();
        Require((string)install.GetValue("UpdateStatus") == "current", "Replayed release was not ignored.");
        Require(install.GetValue("UpdateCache") == null, "Replayed release was staged.");

        install.SetValue("UpdateFloor", UpdateBuild.Sequence);
        install.DeleteValue("UpdateNext");
        byte[] valid = File.ReadAllBytes(asset);
        byte[] corrupt = (byte[])valid.Clone();
        corrupt[corrupt.Length - 1] ^= 1;
        File.WriteAllBytes(asset, corrupt);
        try { MoonUpdate.Check(); throw new Exception("Staged damaged bytes."); }
        catch (InvalidDataException) { }
        Require(!File.Exists(receipt) && (int)install.GetValue("UpdateFailures") == 1, "Invalid retry state.");
        File.WriteAllBytes(asset, valid);
        MoonUpdate.Check();
        Require(install.GetValue("UpdateCache") == null && !File.Exists(receipt), "Retry ignored backoff.");

        install.DeleteValue("UpdateNext");
        MoonUpdate.Check();
        var timer = Stopwatch.StartNew();
        while (!File.Exists(receipt) && timer.Elapsed < TimeSpan.FromSeconds(10)) Thread.Sleep(50);
        Require(File.Exists(receipt), "Verified installer did not launch.");
        Require(File.ReadAllText(receipt) ==
            "/MOONUPDATE /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS",
            "Wrong setup arguments.");
        // A mapped probe may still be releasing its image on the first tick.
        while (true)
        {
            try { MoonUpdate.Check(); break; }
            catch (IOException) { if (timer.Elapsed > TimeSpan.FromSeconds(15)) throw; }
            catch (UnauthorizedAccessException) { if (timer.Elapsed > TimeSpan.FromSeconds(15)) throw; }
            Thread.Sleep(50);
        }
        Require(Directory.GetDirectories(directory, ".moon-update-*").Length == 0, "Cache leaked.");
    }

    static int Main(string[] args)
    {
        try
        {
            if (args.Length > 0 && args[0] == "/MOONUPDATE")
            {
                string here = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
                Require(Path.GetFileName(here).StartsWith(".moon-update-"), "Unexpected installer location.");
                File.WriteAllText("launch.tmp", String.Join(" ", args));
                File.Move("launch.tmp", Path.Combine(Path.GetDirectoryName(here), "launch.txt"));
                return 0;
            }
            UpdateBuild.Modulus = args[0];
            var hkcu = new IntPtr(unchecked((int)0x80000001));
            string scratch = @"Software\MoonCheckTest-" + Guid.NewGuid().ToString("N");
            using (var root = Registry.CurrentUser.CreateSubKey(scratch))
            {
                Require(RegOverridePredefKey(hkcu, root.Handle.DangerousGetHandle()) == 0, "HKCU isolation failed.");
                try
                {
                    using (var key = root.CreateSubKey(@"Software\MoonWM\UserInstall")) Check(key);
                }
                finally
                {
                    Require(RegOverridePredefKey(hkcu, IntPtr.Zero) == 0, "HKCU cleanup failed.");
                    Registry.CurrentUser.DeleteSubKeyTree(scratch);
                }
            }
            Console.WriteLine("Verified update checks, replay rejection, backoff, silent launch and cleanup.");
            return 0;
        }
        catch (Exception error) { Console.Error.WriteLine(error); return 1; }
    }
}
