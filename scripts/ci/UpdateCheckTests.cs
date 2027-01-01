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

    static void CheckSchedule()
    {
        var start = new DateTime(2026, 12, 31, 23, 45, 6, DateTimeKind.Utc);
        string next = Schedule.NextCheck(start);
        Require(long.Parse(next) == start.AddMinutes(30).Ticks, "Expected a 30-minute check interval.");
        Require(!Schedule.IsDue(start, next, "current") &&
            !Schedule.IsDue(start.AddMinutes(15), next, "current") &&
            !Schedule.IsDue(start.AddMinutes(29).AddSeconds(-1), next, "current"),
            "A local wake contacted the feed early.");
        Require(Schedule.IsDue(start.AddMinutes(30).AddSeconds(-5), next, "current") &&
            Schedule.IsDue(start.AddMinutes(30), next, "current"), "Launch timing delayed a check to 45 minutes.");
        Require(Schedule.IsDue(start.AddDays(1), next, "current"), "A missed check did not catch up after sleep.");
        Require(!Schedule.IsDue(start.AddMinutes(30).AddSeconds(-5), next, "retry-WebException") &&
            !Schedule.IsDue(start, start.AddHours(4).Ticks.ToString(), "retry-WebException"),
            "A regular check shortened the retry backoff.");
        Require(Schedule.IsDue(start, start.AddHours(6).Ticks.ToString(), "current") &&
            Schedule.IsDue(start, null, null) && Schedule.IsDue(start, "invalid", "current"),
            "A stale or missing deadline blocked updates.");
    }

    static void Check(RegistryKey install)
    {
        string directory = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
        string asset = Path.Combine(directory, ".feed", "moon-2026.12.06-0-windows-x64-user-setup.exe");
        string receipt = Path.Combine(directory, "launch.txt");
        install.SetValue("Directory", directory);
        LiveUpgrade.Run("live-reset", directory);
        using (var task = new Mutex(false, @"Global\" + Schedule.Name()))
            Require(MoonUpdate.Query() == "busy" && MoonUpdate.Check(true) == MoonUpdate.Result.Busy,
                "Settings raced a scheduled check.");
        using (var gate = new Mutex(false, @"Global\MoonWM.InstallOrRemove"))
            Require(MoonUpdate.Query() == "busy" && MoonUpdate.Check(true) == MoonUpdate.Result.Busy,
                "Settings raced Setup.");
        install.SetValue("UpdateStatus", "installing");
        Require(MoonUpdate.Query() == "busy", "Settings raced the Setup handoff.");
        install.DeleteValue("UpdateStatus");
        install.SetValue("UpdateFloor", "43");
        Require(MoonUpdate.Query() == "held", "Settings offered a previously rejected update.");
        var started = DateTime.UtcNow;
        MoonUpdate.Check();
        Require((string)install.GetValue("UpdateStatus") == "current", "Replayed release was not ignored.");
        Require(install.GetValue("UpdateCache") == null, "Replayed release was staged.");
        Require(MoonUpdate.Check(true) == MoonUpdate.Result.Held &&
            MoonUpdate.Check(true) == MoonUpdate.Result.Throttled &&
            install.GetValue("UpdateCache") == null, "A forced update bypassed the release floor or cooldown.");
        install.DeleteValue("UpdateRequested");

        install.SetValue("UpdateFloor", UpdateBuild.Sequence);
        var next = (string)install.GetValue("UpdateNext");
        long deadline = long.Parse(next);
        Require(deadline >= started.AddMinutes(30).Ticks && deadline <= DateTime.UtcNow.AddMinutes(30).Ticks,
            "Unexpected successful check deadline.");
        MoonUpdate.Check();
        Require(MoonUpdate.Query() == "2026.12.06-0", "Settings missed a signed release between checks.");
        Require((string)install.GetValue("UpdateNext") == next &&
            (string)install.GetValue("UpdateStatus") == "current" &&
            install.GetValue("UpdateCache") == null && !File.Exists(receipt),
            "A Settings query changed the schedule or staged an installer.");
        install.SetValue("UpdateSequence", "43");
        Require(MoonUpdate.Query() == "current" && MoonUpdate.Check(true) == MoonUpdate.Result.Current,
            "Settings offered the installed release.");
        install.DeleteValue("UpdateRequested");
        install.SetValue("UpdateSequence", UpdateBuild.Sequence);
        install.DeleteValue("UpdateNext");
        byte[] valid = File.ReadAllBytes(asset);
        byte[] corrupt = (byte[])valid.Clone();
        corrupt[corrupt.Length - 1] ^= 1;
        File.WriteAllBytes(asset, corrupt);
        try { MoonUpdate.Check(); throw new Exception("Staged damaged bytes."); }
        catch (InvalidDataException) { }
        Require(!File.Exists(receipt) && (int)install.GetValue("UpdateFailures") == 1, "Invalid retry state.");
        try { MoonUpdate.Check(true); throw new Exception("Settings staged damaged bytes."); }
        catch (InvalidDataException) { }
        Require(!File.Exists(receipt) && (int)install.GetValue("UpdateFailures") == 2 &&
            MoonUpdate.Check(true) == MoonUpdate.Result.Throttled,
            "A manual request bypassed integrity verification or did not throttle retries.");
        install.DeleteValue("UpdateRequested");
        File.WriteAllBytes(asset, valid);
        MoonUpdate.Check();
        Require(install.GetValue("UpdateCache") == null && !File.Exists(receipt), "Retry ignored backoff.");

        // A previous upgrade is awaiting the running daemon's acknowledgement.
        // A manual request may finish it, but must never bypass the trial.
        install.SetValue("UpdateStatus", "pending");
        install.SetValue("PendingUpdate", UpdateBuild.Version);
        install.SetValue("PendingSince", DateTime.UtcNow.Ticks.ToString());
        using (var state = install.CreateSubKey("LiveUpgrade")) state.SetValue("Phase", "pending");
        Require(MoonUpdate.Check(true) == MoonUpdate.Result.Pending && !File.Exists(receipt),
            "A manual update overwrote an unconfirmed trial.");
        using (var health = Registry.CurrentUser.CreateSubKey(@"Software\MoonWM\UpdateHealth"))
            health.SetValue("User", UpdateBuild.Version + ":confirmed");
        install.SetValue("UpdateNext", Schedule.NextCheck(DateTime.UtcNow));
        Require(MoonUpdate.Check(true) == MoonUpdate.Result.Launched && install.GetValue("PendingUpdate") == null,
            "A confirmed upgrade or a future automatic deadline blocked a manual update.");
        Require(MoonUpdate.Check(true) == MoonUpdate.Result.Busy &&
            MoonUpdate.Check() == MoonUpdate.Result.Busy && install.GetValue("UpdateCache") != null,
            "Another check disturbed Setup while it was taking the lock.");
        var timer = Stopwatch.StartNew();
        while (!File.Exists(receipt) && timer.Elapsed < TimeSpan.FromSeconds(10)) Thread.Sleep(50);
        Require(File.Exists(receipt), "Verified installer did not launch.");
        Require(File.ReadAllText(receipt) ==
            "/MOONUPDATE /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS",
            "Wrong setup arguments.");
        // The probe recorded the launch instead of committing Setup's usual
        // status. Complete the handoff before the next local cleanup tick.
        install.SetValue("UpdateStatus", "current");
        install.SetValue("UpdateNext", Schedule.NextCheck(DateTime.UtcNow));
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
            CheckSchedule();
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
            Console.WriteLine("Verified scheduled and manual updates, trial protection, replay and corruption rejection, backoff, silent launch and cleanup.");
            return 0;
        }
        catch (Exception error) { Console.Error.WriteLine(error); return 1; }
    }
}
