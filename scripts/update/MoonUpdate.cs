using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Security.Principal;
using System.Threading;

// A short-lived scheduled action. No command, URL or path crosses from the
// interactive desktop into this process. Setup owns all executable replacement.
internal static class MoonUpdate
{
    static readonly CultureInfo Invariant = CultureInfo.InvariantCulture;
    static readonly bool Machine = UpdateBuild.Protected;
    static readonly RegistryKey Hive = Machine ? Registry.LocalMachine : Registry.CurrentUser;
    static readonly string Registration = @"Software\MoonWM\" + (Machine ? "MachineInstall" : "UserInstall");
    const string Health = @"Software\MoonWM\UpdateHealth";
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

    static string Cache(string path) { return Path.Combine(path, ".moon-update"); }

    static void Clean(string path)
    {
        string cache = Cache(path);
        if (!Directory.Exists(cache)) return;
        if ((File.GetAttributes(cache) & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException("Update cache");
        File.Delete(Path.Combine(cache, "setup.exe"));
        if (Directory.GetFileSystemEntries(cache).Length == 0) Directory.Delete(cache);
    }

    static bool IsCurrent(RegistryKey key, string path)
    {
        return UpdateBuild.Sequence != "0" && Value(key, "UpdateArchitecture") == UpdateBuild.Architecture &&
            String.Equals(AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\'), path, StringComparison.OrdinalIgnoreCase) &&
            String.Equals(Path.GetFileName(Environment.GetCommandLineArgs()[0]), "MoonUpdate.exe", StringComparison.OrdinalIgnoreCase);
    }

    // A session can only report the result of a specific, already installed
    // trial. There is no channel to select files, commands or rollback versions.
    static bool Rejected(string version, out bool confirmed)
    {
        confirmed = false;
        bool rejected = false;
        string[] accounts = Machine ? Registry.Users.GetSubKeyNames() : new[] { "" };
        foreach (string account in accounts)
        {
            if (Machine && (!account.StartsWith("S-1-", StringComparison.Ordinal) ||
                account.EndsWith("_Classes", StringComparison.OrdinalIgnoreCase))) continue;
            try
            {
                using (var key = Machine ? Registry.Users.OpenSubKey(account + "\\" + Health) :
                    Registry.CurrentUser.OpenSubKey(Health))
                {
                    if (key == null) continue;
                    string state = Value(key, Machine ? "Machine" : "User");
                    confirmed |= state == version + ":confirmed";
                    rejected |= state == version + ":rejected";
                }
            }
            catch (UnauthorizedAccessException) { }
            catch (System.Security.SecurityException) { }
            catch (IOException) { }
        }
        return rejected && !confirmed;
    }

    static bool ResolveTrial(RegistryKey key, string path)
    {
        string version = Value(key, "PendingUpdate");
        if (version == null) return true;
        bool confirmed;
        bool rejected = Rejected(version, out confirmed);
        long since = long.Parse(Value(key, "PendingSince"), Invariant);
        if (rejected)
        {
            LiveUpgrade.Run("live-reject", path);
            key.SetValue("UpdateStatus", "rejected");
            return false;
        }
        if (confirmed || DateTime.UtcNow.Ticks - since > TimeSpan.FromHours(24).Ticks)
            LiveUpgrade.Run("live-finalize", path);
        return Value(key, "PendingUpdate") == null;
    }

    static void Next(RegistryKey key, string status, bool failure)
    {
        int failures = failure ? Math.Min(5, Math.Max(0, Convert.ToInt32(key.GetValue("UpdateFailures", 0), Invariant)) + 1) : 0;
        int minutes = failure ? 15 << (failures - 1) : 360;
        key.SetValue("UpdateNext", DateTime.UtcNow.AddMinutes(minutes + new Random().Next(15)).Ticks.ToString(Invariant));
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

    static void Install(RegistryKey key, string path, UpdateFeed feed, MemoryStream download)
    {
        var directory = Directory.CreateDirectory(Cache(path));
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
            Next(key, "installing", true);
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
    static Mutex Gate()
    {
        bool created;
        var mutex = new Mutex(false, LockName, out created);
        if (created) return mutex;
        mutex.Dispose();
        return null;
    }

    static void Check()
    {
        if (Machine && !WindowsIdentity.GetCurrent().IsSystem) throw new UnauthorizedAccessException();
        bool created;
        using (var single = new Mutex(false, @"Global\" + Schedule.Name(), out created))
        {
            if (!created) return;
            using (var key = Hive.OpenSubKey(Registration, true))
            {
                if (key == null) return;
                string path;
                using (var gate = Gate())
                {
                    if (gate == null) return;
                    path = DirectoryOf(key);
                    if (!IsCurrent(key, path)) return;
                    LiveUpgrade.Run("live-recover", path);
                    Clean(path);
                    if (!ResolveTrial(key, path)) return;
                    long next;
                    long now = DateTime.UtcNow.Ticks;
                    if (long.TryParse(Value(key, "UpdateNext"), out next) && next > now &&
                        next - now <= TimeSpan.FromHours(7).Ticks) return;
                }
                try
                {
                    UpdateFeed feed = Latest();
                    if (!Newer(key, feed))
                    {
                        Next(key, "current", false);
                        return;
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
                                !Newer(key, feed) || Value(key, "PendingUpdate") != null) return;
                            Install(key, path, feed, bytes);
                        }
                    }
                }
                catch (Exception error)
                {
                    // Do not persist network URLs, proxy details or local paths.
                    Next(key, "retry-" + error.GetType().Name, true);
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
            if (action == "check") { Check(); return 0; }
            using (RegistryKey key = Hive.OpenSubKey(Registration))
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
                    Clean(directory);
                }
                else if (action.StartsWith("live-", StringComparison.Ordinal)) LiveUpgrade.Run(action, directory);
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
