using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Security.Principal;
using System.Threading;

// A short-lived update action. No URL, command or path is accepted from
// Settings. Setup owns all executable replacement.
internal static class MoonUpdate
{
    static readonly CultureInfo Invariant = CultureInfo.InvariantCulture;
    static readonly bool Machine = UpdateBuild.Protected;
    static readonly RegistryKey Hive = Machine ? Registry.LocalMachine : Registry.CurrentUser;
    static readonly string Registration = @"Software\MoonWM\" + (Machine ? "MachineInstall" : "UserInstall");
    const string LockName = @"Global\MoonWM.InstallOrRemove";

    static string Value(RegistryKey key, string field)
    {
        return key.GetValue(field, null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string;
    }

    static string DirectoryOf(RegistryKey key)
    {
        string path = Value(key, "Directory");
        if (String.IsNullOrEmpty(path) || !String.Equals(Path.GetFullPath(path), path, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Missing installation");
        if (Machine)
        {
            if (!String.Equals(InstallationSecurity.InstallDirectory, path, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Unexpected machine location");
            InstallationSecurity.CheckInstallationPath();
        }
        return path;
    }

    static string Cache(string path, string id)
    {
        return Path.Combine(path, ".moon-update-" + Guid.ParseExact(id, "N").ToString("N"));
    }

    // Clean only a directory reserved by this installation. Never treat an
    // unrelated setup.exe, including one in a pre-existing folder, as ours.
    static void Clean(RegistryKey key, string path)
    {
        string id = Value(key, "UpdateCache");
        if (id == null) return;
        string cache = Cache(path, id);
        if (Directory.Exists(cache))
        {
            if ((File.GetAttributes(cache) & FileAttributes.ReparsePoint) != 0)
                throw new InvalidDataException("Update cache");
            File.Delete(Path.Combine(cache, "setup.exe"));
            if (Directory.GetFileSystemEntries(cache).Length == 0) Directory.Delete(cache);
        }
        key.DeleteValue("UpdateCache");
    }

    static bool IsCurrent(RegistryKey key, string path)
    {
        return UpdateBuild.Sequence != "0" && Value(key, "UpdateArchitecture") == UpdateBuild.Architecture &&
            String.Equals(AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\'), path, StringComparison.OrdinalIgnoreCase) &&
            String.Equals(Path.GetFileName(Environment.GetCommandLineArgs()[0]), "MoonUpdate.exe", StringComparison.OrdinalIgnoreCase);
    }

    static bool ResolveTrial(RegistryKey key, string path)
    {
        string version = Value(key, "PendingUpdate");
        if (version == null) return true;
        bool confirmed;
        long since = long.Parse(Value(key, "PendingSince"), Invariant);
        if (TrialHealth.Rejected(path, version, since, out confirmed))
        {
            LiveUpgrade.Run("live-reject", path);
            key.SetValue("UpdateStatus", "rejected");
            return false;
        }
        if (confirmed || DateTime.UtcNow.Ticks - since > TimeSpan.FromHours(24).Ticks)
            LiveUpgrade.Run("live-finalize", path);
        return Value(key, "PendingUpdate") == null;
    }

    static void ScheduleRetry(RegistryKey key, string status)
    {
        int failures = Math.Min(5, Math.Max(0, Convert.ToInt32(key.GetValue("UpdateFailures", 0), Invariant)) + 1);
        int minutes = Schedule.TaskMinutes << (failures - 1);
        int jitter = new Random().Next(Schedule.TaskMinutes);
        key.SetValue("UpdateNext", DateTime.UtcNow.AddMinutes(minutes + jitter).Ticks.ToString(Invariant));
        key.SetValue("UpdateFailures", failures);
        key.SetValue("UpdateStatus", status);
    }

    static UpdateFeed Latest()
    {
        using (var bytes = new MemoryStream())
        {
            UpdateTransport.Download(UpdateFeed.Latest, bytes, UpdateFeed.MaxMetadata);
            return UpdateFeed.Verify(bytes.ToArray(), DateTime.UtcNow);
        }
    }

    static bool Newer(RegistryKey key, UpdateFeed feed)
    {
        return feed.sequence > int.Parse(Value(key, "UpdateFloor"), Invariant) &&
            feed.sequence > int.Parse(Value(key, "UpdateSequence"), Invariant) &&
            feed.version != Value(key, "UpdateVersion") && feed.commit != Value(key, "UpdateCommit");
    }

    // Settings runs as the signed-in user, even for a machine installation.
    // This read-only check shares the scheduled task's feed and release policy.
    internal static string Query()
    {
        // Setup replaces this executable. Leave it free while the scheduled
        // check runs, including the handoff between Install and Setup.
        using (var single = QueryLock(@"Global\" + Schedule.Name()))
        {
            if (single == null) return "busy";
            using (var gate = QueryLock(LockName))
            using (var key = Hive.OpenSubKey(Registration, false))
            {
                if (gate == null) return "busy";
                if (key == null || !IsCurrent(key, DirectoryOf(key)))
                    throw new InvalidDataException("Missing update registration");
                if (Value(key, "UpdateStatus") == "installing") return "busy";
                var feed = Latest();
                if (Newer(key, feed)) return feed.version;
                return feed.sequence > int.Parse(Value(key, "UpdateSequence"), Invariant) ?
                    "held" : "current";
            }
        }
    }

    static void Install(RegistryKey key, string path, UpdateFeed feed, MemoryStream download, Mutex gate)
    {
        string id = Guid.NewGuid().ToString("N");
        string cache = Cache(path, id);
        if (Directory.Exists(cache) || File.Exists(cache)) throw new IOException("Occupied update directory");
        key.SetValue("UpdateCache", id);
        key.Flush();
        var directory = Directory.CreateDirectory(cache);
        if (Machine) InstallationSecurity.CheckAccess(directory);
        if ((directory.Attributes & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException("Update cache");
        string file = Path.Combine(directory.FullName, "setup.exe");
        using (var writer = new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.None))
        {
            download.WriteTo(writer);
            writer.Flush(true);
        }
        // Hold a deny-write/deny-delete handle across validation and process creation.
        using (var reader = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.Read))
        {
            feed.CheckFile(reader);
            if (Machine) InstallationSecurity.CheckInstallationPath();
            if (FileVersionInfo.GetVersionInfo(file).ProductVersion.TrimEnd() != feed.version)
                throw new InvalidDataException("Installer version");
            ScheduleRetry(key, "installing");
            // Setup performs another sequence and registration check under
            // this same lock. Retain the pinned file handle across the launch.
            gate.Dispose();
            using (var child = Process.Start(new ProcessStartInfo {
                FileName = file,
                Arguments = "/MOONUPDATE /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS",
                WorkingDirectory = directory.FullName,
                UseShellExecute = false,
                CreateNoWindow = true,
                WindowStyle = ProcessWindowStyle.Hidden
            }))
            {
                if (child == null) throw new IOException("Setup failed to launch");
            }
        }
        // Exit so the installer can update the task image itself. Setup takes
        // its own lock and rechecks registration, sequence and file ownership.
    }

    // Match Inno's existence-based lock (including across logon sessions).
    static Mutex Gate(string name = LockName)
    {
        bool created;
        var mutex = new Mutex(false, name, out created);
        if (created) return mutex;
        mutex.Dispose();
        return null;
    }

    static Mutex QueryLock(string name)
    {
        // A SYSTEM-owned update mutex can deny access to a regular user.
        try { return Gate(name); }
        catch (UnauthorizedAccessException) { return null; }
    }

    // Exit codes for the fixed "install" action, shared with moon-win. A
    // successful launch is not proof of installation. Settings waits for
    // Setup to publish the new version before reporting success.
    // Bit 29 distinguishes our replies from Windows errors, e.g. access denied (5).
    internal enum Result { Launched = 0, Busy = 0x20000001, Pending, Current, Held, Throttled }

    internal static Result Check(bool onDemand = false)
    {
        var started = DateTime.UtcNow;
        if (Machine && !WindowsIdentity.GetCurrent().IsSystem) throw new UnauthorizedAccessException();
        bool created;
        using (var single = new Mutex(false, @"Global\" + Schedule.Name(), out created))
        {
            if (!created) return Result.Busy;
            using (var key = Hive.OpenSubKey(Registration, true))
            {
                if (key == null) return Result.Busy;
                string path;
                using (var gate = Gate())
                {
                    if (gate == null) return Result.Busy;
                    path = DirectoryOf(key);
                    if (!IsCurrent(key, path)) return Result.Busy;
                    LiveUpgrade.Run("live-recover", path);
                    // Setup is taking over the installation gate. Never
                    // remove its cache or launch a second installer in the gap.
                    if (Value(key, "UpdateStatus") == "installing" &&
                        !Schedule.IsDue(started, Value(key, "UpdateNext"), "installing"))
                        return Result.Busy;
                    Clean(key, path);
                    if (!ResolveTrial(key, path)) return Result.Pending;
                    if (onDemand)
                    {
                        // Multiple Settings windows and desktop sessions can
                        // request the same machine task. Bound forced downloads
                        // without changing the automatic check deadline.
                        long last;
                        if (long.TryParse(Value(key, "UpdateRequested"), NumberStyles.None, Invariant, out last) &&
                            last <= started.Ticks && started.Ticks - last < TimeSpan.TicksPerMinute)
                            return Result.Throttled;
                        key.SetValue("UpdateRequested", started.Ticks.ToString(Invariant));
                    }
                    else if (!Schedule.IsDue(started, Value(key, "UpdateNext"), Value(key, "UpdateStatus")))
                        return Result.Current;
                }
                try
                {
                    UpdateFeed feed = Latest();
                    if (!Newer(key, feed))
                    {
                        key.SetValue("UpdateNext", Schedule.NextCheck(started));
                        key.SetValue("UpdateFailures", 0);
                        key.SetValue("UpdateStatus", "current");
                        return feed.sequence > int.Parse(Value(key, "UpdateSequence"), Invariant) ?
                            Result.Held : Result.Current;
                    }
                    using (var bytes = new MemoryStream((int)feed.Selected().bytes))
                    {
                        UpdateTransport.Download(feed.AssetUrl(), bytes, feed.Selected().bytes);
                        var current = Latest();
                        if (current.sequence != feed.sequence || current.commit != feed.commit ||
                            current.version != feed.version || current.Selected().sha256 != feed.Selected().sha256)
                            throw new InvalidDataException("Release changed during download");
                        using (var gate = Gate())
                        {
                            if (gate == null || DirectoryOf(key) != path || !IsCurrent(key, path) ||
                                !Newer(key, feed) || Value(key, "PendingUpdate") != null) return Result.Busy;
                            Install(key, path, feed, bytes, gate);
                            return Result.Launched;
                        }
                    }
                }
                catch (Exception error)
                {
                    // Do not persist network URLs, proxy details or local paths.
                    ScheduleRetry(key, "retry-" + error.GetType().Name);
                    throw;
                }
            }
        }
    }

    static int Main(string[] args)
    {
        try
        {
            if (args.Length != 1) return 2;
            string action = args[0];
            if (action == "query") { Console.WriteLine(Query()); return 0; }
            if (action == "check") { Check(); return 0; }
            if (action == "install") return (int)Check(true);
            using (RegistryKey key = Hive.OpenSubKey(Registration, action == "unregister"))
            {
                if (key == null)
                {
                    if (action == "unregister") return 0;
                    throw new InvalidDataException("Missing installation");
                }
                string directory = DirectoryOf(key);
                if (action == "register") Schedule.Configure(directory, UpdateBuild.Sequence != "0");
                else if (action == "unregister")
                {
                    Schedule.Configure(directory, false);
                    Clean(key, directory);
                }
                else if (action.StartsWith("live-", StringComparison.Ordinal))
                {
                    if (action == "live-commit") Schedule.EnsureInstallTask(directory);
                    LiveUpgrade.Run(action, directory);
                }
                else return 2;
            }
            return 0;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine("Moon update: " + error.Message);
            return 1;
        }
    }
}
